use super::super::tests::{START, registry, with_player};
use super::*;
use crate::craft::{JobOrigin, OrderRequest, place_order};
use crate::economy::{AccountId, BookingPurpose, Bookings, Party};
use crate::intents::IntentError;
use crate::maintenance::MaintenanceEventKind;
use crate::population::object_id;
use crate::rent::RentEvent;
use crate::world::SimWorld;
use city_content::{ObjectOverride, PlayerStartDef};
use city_core::Intent;

fn messages(sim: &SimWorld) -> Vec<(SimTime, MessageKind)> {
    let all = sim.player_messages();
    all.map(|m| (m.at, m.kind.clone())).collect()
}

fn defect_of(sim: &SimWorld, object: ObjectId) -> MessageKind {
    let defect = sim.defects().open_at(object).unwrap();
    MessageKind::Defect {
        defect: defect.id,
        object,
        type_id: defect.type_id.clone(),
    }
}

/// Der Mieter hinter `event`, auch wenn der Vertrag schon beendet ist.
fn tenant(sim: &SimWorld, event: &RentEvent) -> HouseholdId {
    let contracts = sim.contracts();
    let mut all = contracts.active.values().chain(contracts.ended.values());
    all.find(|c| c.id == event.contract).unwrap().tenant
}

/// Vier Wochen ohne Geld in einer teuren Wohnung, bis zur Räumung: Jede angenommene
/// Sozialleistung, Miete, Mahnung, Kündigung und Räumung gibt genau eine Nachricht mit
/// ihren Zahlen, in der Reihenfolge der Ereignisse. Nachzahlungen und die Nachbarn
/// geben keine.
#[test]
fn geld_und_mietvertrag_bis_zur_raeumung() {
    let mut reg = registry();
    let mut def = reg.district("mini").unwrap().clone();
    def.id = "teuer".into();
    let mut units = def.buildings.iter_mut().flat_map(|b| &mut b.units);
    let flat = units.find(|u| u.id == "a_flat_2").unwrap();
    flat.rent = Some(Money::from_euros(200));
    drop(units);
    reg.insert_district(def).unwrap();
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "teuer").unwrap();
    let broke = PlayerStartDef {
        balance: Some(Money::ZERO),
        ..PlayerStartDef::default()
    };
    sim.spawn_player(&reg, "teuer", &broke).unwrap();
    let household = sim.player_household().unwrap();
    let account = Party::Account(AccountId::Household(household));

    let mut want = Vec::new();
    let (mut silent, mut others) = (0, 0);
    let eviction = SimTime::at(28, 8, 0);
    for day in 0..=28 {
        sim.run_until(SimTime::at(day, 8, 0) + 1, true);
        let bookings = sim.world_mut().resource_mut::<Bookings>().drain();
        for b in bookings {
            if b.purpose == BookingPurpose::SocialBenefit && b.to == account {
                assert_eq!(b.result, Ok(()));
                want.push((b.at, MessageKind::SocialBenefit { amount: b.amount }));
            }
        }
        for event in sim.drain_rent_events() {
            if tenant(&sim, &event) != household {
                others += 1;
                continue;
            }
            let contract = event.contract;
            let kind = match event.kind {
                RentEventKind::Charged {
                    charge,
                    paid,
                    arrears,
                } => MessageKind::Rent {
                    contract,
                    charged: charge.total(),
                    paid,
                    arrears,
                },
                // Von Tag 8 auf 14 und von 14 auf 21.
                RentEventKind::Reminder { arrears } => MessageKind::Reminder {
                    contract,
                    arrears,
                    next: Some(event.at + 6 * SimTime::TICKS_PER_DAY),
                },
                RentEventKind::SecondReminder { arrears, fee } => MessageKind::SecondReminder {
                    contract,
                    arrears,
                    fee,
                    next: Some(event.at + 7 * SimTime::TICKS_PER_DAY),
                },
                RentEventKind::Terminated {
                    arrears,
                    eviction_at,
                } => MessageKind::Termination {
                    contract,
                    arrears,
                    eviction_at,
                },
                RentEventKind::Ended {
                    arrears, refund, ..
                } => MessageKind::Eviction {
                    contract,
                    arrears,
                    refund,
                },
                _ => {
                    silent += 1;
                    continue;
                }
            };
            want.push((event.at, kind));
        }
    }
    assert!(sim.player_homeless(), "geräumt");
    // Zuletzt kommt, was mit seinen Sachen ist.
    let mut got = messages(&sim);
    let stored = got.pop();
    assert!(matches!(stored, Some((at, MessageKind::Stored { .. })) if at == eviction));
    assert_eq!(got, want);
    assert!(others > 0 && silent > 0, "{others} {silent}");
    let count = |pick: fn(&MessageKind) -> bool| got.iter().filter(|(_, k)| pick(k)).count();
    assert_eq!(
        [
            count(|k| matches!(k, MessageKind::SocialBenefit { .. })),
            count(|k| matches!(k, MessageKind::Rent { .. })),
            count(|k| matches!(k, MessageKind::Reminder { .. })),
            count(|k| matches!(k, MessageKind::SecondReminder { .. })),
            count(|k| matches!(k, MessageKind::Termination { .. })),
            count(|k| matches!(k, MessageKind::Eviction { .. })),
        ],
        // Am Tag der Räumung kommt noch Sozialleistung, aber keine Miete mehr.
        [4, 3, 1, 1, 1, 1]
    );
    assert!(matches!(
        got.last(),
        Some((at, MessageKind::Eviction { .. })) if *at == eviction
    ));
    assert_eq!(sim.player_unread(), got.len() + 1);
    assert!(sim.player_messages().map(|m| m.id).eq(0..=got.len() as u64));
}

/// Ausfall und Reparatur in der eigenen Wohnung geben je eine Nachricht, auch wenn er
/// nicht gemeldet hat. Der Nachbar bekommt seinen Hahn repariert, ohne dass der
/// Spieler davon hört.
#[test]
fn ausfall_und_reparatur() {
    let (mut sim, _) = with_player(&registry(), &START);
    let [faucet, other] = ["a_flat_2_faucet", "a_flat_1_faucet"].map(|k| object_id("mini", k));
    let failed_at = SimTime::at(0, 8, 2);
    sim.run_until(failed_at, true);
    assert!(sim.fail_object_for_test(other));
    assert_eq!(messages(&sim), []);
    assert!(sim.fail_object_for_test(faucet));
    assert!(!sim.fail_object_for_test(faucet), "schon kaputt");
    let broken = defect_of(&sim, faucet);
    let found = messages(&sim);
    assert_eq!(found, [(failed_at, broken.clone())]);

    for object in [faucet, other] {
        let defect = sim.defects().open_at(object).unwrap();
        let request = OrderRequest {
            object,
            payer: defect.owner.clone().unwrap(),
            origin: JobOrigin::OwnerPolicy,
            defect: Some(defect.id),
        };
        place_order(sim.world_mut(), request, failed_at).unwrap();
    }
    let events = sim.drain_maintenance_events();
    assert!(!events.is_empty());
    sim.run_until(SimTime::at(1, 16, 0), true);
    let events = sim.drain_maintenance_events();
    let repaired: Vec<_> = events
        .iter()
        .filter_map(|e| match e.kind {
            MaintenanceEventKind::Repaired { object, .. } => Some((e.at, object)),
            _ => None,
        })
        .collect();
    assert_eq!(repaired.len(), 2, "{events:?}");
    let &(at, _) = repaired.iter().find(|r| r.1 == faucet).unwrap();
    let MessageKind::Defect {
        defect,
        object,
        type_id,
    } = broken.clone()
    else {
        unreachable!()
    };
    let fixed = MessageKind::Repair {
        defect,
        object,
        type_id,
    };
    assert_eq!(messages(&sim), [(failed_at, broken), (at, fixed)]);
}

/// Was beim Einzug schon kaputt ist, meldet das Postfach sofort und einmal. „Anders
/// heil“ ohne Handwerker gibt keine Nachricht.
#[test]
fn defekt_ab_start() {
    let mut reg = registry();
    let broken = ObjectOverride {
        broken: Some(true),
        ..ObjectOverride::default()
    };
    for key in ["a_flat_1_radiator", "a_flat_2_radiator"] {
        reg.override_placed_object("mini", key, &broken).unwrap();
    }
    let mut empty = SimWorld::new(1, &reg);
    empty.populate_district(&reg, "mini").unwrap();
    assert_eq!(*empty.world().resource::<Mailbox>(), Mailbox::default());

    let (mut sim, _) = with_player(&reg, &START);
    let radiator = object_id("mini", "a_flat_2_radiator");
    let want = [(SimTime(0), defect_of(&sim, radiator))];
    assert_eq!(messages(&sim), want);
    assert!(sim.set_object_flag(radiator, "broken", false));
    sim.run_until(SimTime::at(0, 1, 0), true);
    assert_eq!(messages(&sim), want);
}

/// Gelesen wird bis einschließlich `up_to`; was danach kommt, bleibt ungelesen. Das
/// steht im Hash.
#[test]
fn gelesen_bis() {
    let (mut sim, _) = with_player(&registry(), &START);
    let read = |sim: &mut SimWorld, up_to| -> Result<Vec<bool>, IntentError> {
        sim.push_intent(sim.now(), Intent::MarkMessagesRead { up_to })?;
        sim.step();
        Ok(sim.player_messages().map(|m| m.read).collect())
    };
    assert_eq!(read(&mut sim, u64::MAX), Ok(vec![]), "leeres Postfach");
    for key in ["radiator", "faucet", "bed"] {
        assert!(sim.fail_object_for_test(object_id("mini", &format!("a_flat_2_{key}"))));
    }
    assert_eq!(sim.player_unread(), 3);
    assert_eq!(read(&mut sim, 1), Ok(vec![true, true, false]));
    assert_eq!(read(&mut sim, 0), Ok(vec![true, true, false]));
    assert_eq!(sim.player_unread(), 1);
    assert_eq!(read(&mut sim, 99), Ok(vec![true; 3]));
    assert!(sim.fail_object_for_test(object_id("mini", "a_flat_2_stove")));
    assert_eq!(sim.player_unread(), 1, "erst nach dem Lesen gekommen");
}

/// Ohne Wohnung geht lesen weiter. Was in der alten Wohnung kaputtgeht, betrifft ihn nicht,
/// melden kann er es auch nicht.
#[test]
fn lesen_nach_der_raeumung() {
    let (mut sim, _) = with_player(&registry(), &START);
    let household = sim.player_household().unwrap();
    let contract = sim.contracts().of_tenant(household).unwrap().id;
    let eight = SimTime::at(1, 8, 0);
    assert!(sim.force_eviction_for_test(contract, eight));
    sim.run_until(eight + 1, true);
    assert!(sim.player_homeless());
    let found = messages(&sim);
    assert!(
        matches!(
            found[..],
            [
                (_, MessageKind::Termination { .. }),
                (_, MessageKind::Eviction { .. }),
                (_, MessageKind::Stored { .. })
            ]
        ),
        "{found:?}"
    );
    // Auch ein Defekt in seiner alten Wohnung betrifft ihn nicht mehr.
    let stove = object_id("mini", "a_flat_2_stove");
    assert!(sim.fail_object_for_test(stove));
    assert_eq!(sim.player_unread(), 3);
    sim.push_intent(sim.now(), Intent::MarkMessagesRead { up_to: 2 })
        .unwrap();
    sim.step();
    assert_eq!((sim.player_messages().len(), sim.player_unread()), (3, 0));
    assert_eq!(sim.inputs().pending_choices, []);
    assert_eq!(sim.player_rent(), None);
    // Am Zahltag kommt der Grundbedarf, aber keine Miete.
    sim.run_until(SimTime::at(7, 8, 0) + 1, true);
    let last = sim.player_messages().next_back().unwrap();
    assert!(matches!(last.kind, MessageKind::SocialBenefit { .. }));
    assert_eq!(sim.player_messages().len(), 4);
    // Und melden kann er ihn auch nicht mehr.
    sim.push_intent(sim.now(), Intent::ReportDefect { object: stove })
        .unwrap();
    sim.step();
    assert_eq!(sim.defects().open_at(stove).unwrap().report, None);
    assert_eq!(sim.player_messages().len(), 4);
}

fn benefit(cents: i64) -> MessageKind {
    let amount = Money(cents);
    MessageKind::SocialBenefit { amount }
}

/// Die älteste gelesene fällt zuerst weg, ohne gelesene die älteste. Die neue bleibt
/// auch bei der kleinsten Grenze, und eine gesenkte Grenze gilt sofort.
#[test]
fn obergrenze() {
    let mut mailbox = Mailbox::default();
    let ids = |m: &Mailbox| m.messages.iter().map(|m| m.id).collect::<Vec<_>>();
    for n in 0..3 {
        mailbox.push(SimTime(n), benefit(n as i64), 3);
    }
    assert_eq!(ids(&mailbox), [0, 1, 2]);
    mailbox.messages[1].read = true;
    mailbox.messages[2].read = true;
    let mut push = |limit| {
        mailbox.push(SimTime(9), benefit(9), limit);
        ids(&mailbox)
    };
    assert_eq!(push(3), [0, 2, 3]);
    assert_eq!(push(3), [0, 3, 4]);
    assert_eq!(push(3), [3, 4, 5]);
    assert_eq!(push(2), [5, 6]);
    assert_eq!(push(1), [7]);
    assert_eq!(push(1), [8]);
}

/// Die Grenze kommt aus `balance.ron` und gilt im Lauf.
#[test]
fn obergrenze_aus_dem_content() {
    let mut reg = registry();
    reg.balance.player.mailbox_limit = 2;
    let (mut sim, _) = with_player(&reg, &START);
    for key in ["radiator", "faucet", "bed"] {
        assert!(sim.fail_object_for_test(object_id("mini", &format!("a_flat_2_{key}"))));
    }
    let kept: Vec<_> = sim.player_messages().map(|m| m.id).collect();
    assert_eq!(kept, [1, 2]);
}

/// Jede Art und jedes Feld steht im Hash. Ohne Nachricht schreibt das Postfach nichts.
#[test]
fn postfach_im_hash() {
    let hash = |mailbox: &Mailbox| {
        let mut h = StateHasher::default();
        h.write_u64(1);
        mailbox.hash_into(&mut h);
        h.finish()
    };
    let mut nothing = StateHasher::default();
    nothing.write_u64(1);
    assert_eq!(hash(&Mailbox::default()), nothing.finish());

    let contract = ContractId(3);
    let [a, b, c, d] = [10, 11, 12, 13].map(Money);
    let rent = |contract, charged, paid, arrears| MessageKind::Rent {
        contract,
        charged,
        paid,
        arrears,
    };
    let second = |contract, arrears, fee| MessageKind::SecondReminder {
        contract,
        arrears,
        fee,
        next: None,
    };
    let termination = |contract, arrears, at| MessageKind::Termination {
        contract,
        arrears,
        eviction_at: SimTime(at),
    };
    let eviction = |contract, arrears, refund| MessageKind::Eviction {
        contract,
        arrears,
        refund,
    };
    let defect = |id, object, ty: &str| MessageKind::Defect {
        defect: DefectId(id),
        object: ObjectId(object),
        type_id: ty.into(),
    };
    let repair = |id, object, ty: &str| MessageKind::Repair {
        defect: DefectId(id),
        object: ObjectId(object),
        type_id: ty.into(),
    };
    let other = ContractId(4);
    let kinds = [
        benefit(10),
        benefit(11),
        rent(contract, a, b, c),
        rent(other, a, b, c),
        rent(contract, d, b, c),
        rent(contract, a, d, c),
        rent(contract, a, b, d),
        MessageKind::Reminder {
            contract,
            arrears: a,
            next: None,
        },
        MessageKind::Reminder {
            contract: other,
            arrears: a,
            next: None,
        },
        MessageKind::Reminder {
            contract,
            arrears: a,
            next: Some(SimTime(1)),
        },
        MessageKind::Reminder {
            contract,
            arrears: b,
            next: None,
        },
        second(contract, a, b),
        second(other, a, b),
        second(contract, c, b),
        second(contract, a, c),
        termination(contract, a, 5),
        termination(other, a, 5),
        termination(contract, b, 5),
        termination(contract, a, 6),
        eviction(contract, a, b),
        eviction(other, a, b),
        eviction(contract, c, b),
        eviction(contract, a, c),
        defect(1, 2, "bed"),
        defect(2, 2, "bed"),
        defect(1, 3, "bed"),
        defect(1, 2, "stove"),
        repair(1, 2, "bed"),
        repair(2, 2, "bed"),
        repair(1, 3, "bed"),
        repair(1, 2, "stove"),
    ];
    let one = |at, kind: &MessageKind| {
        let mut mailbox = Mailbox::default();
        mailbox.push(SimTime(at), kind.clone(), 9);
        mailbox
    };
    let mut hashes: Vec<u64> = kinds.iter().map(|k| hash(&one(7, k))).collect();
    let base = one(7, &kinds[0]);
    let mut read = base.clone();
    read.messages[0].read = true;
    let mut later = base.clone();
    later.next_id += 1;
    let mut renumbered = base.clone();
    renumbered.messages[0].id += 1;
    let mut emptied = base.clone();
    emptied.messages.clear();
    let mut two = base.clone();
    two.push(SimTime(7), kinds[0].clone(), 9);
    let changed = [one(8, &kinds[0]), read, later, renumbered, emptied, two];
    hashes.extend(changed.iter().map(hash));
    hashes.push(hash(&Mailbox::default()));
    let distinct: std::collections::BTreeSet<u64> = hashes.iter().copied().collect();
    assert_eq!(distinct.len(), hashes.len());

    // Und im Hash der Welt.
    let (mut sim, _) = with_player(&registry(), &START);
    let before = sim.state_hash();
    *sim.world_mut().resource_mut::<Mailbox>() = base;
    assert_ne!(sim.state_hash(), before);
}
