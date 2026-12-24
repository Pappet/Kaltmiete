//! Tests des Warenzustands (Issue #49, Entwurf 1.2–1.3, 7, 10.1).

use super::*;
use proptest::prelude::*;

const BAKERY: &str = "mini/bakery";
const DISPLAY: ObjectId = ObjectId(10);
const FRIDGE: ObjectId = ObjectId(20);

fn business() -> AccountId {
    AccountId::Business(BAKERY.into())
}

fn household(n: u32) -> AccountId {
    AccountId::Household(city_core::HouseholdId(n))
}

fn bag(agent: u32) -> ItemLocation {
    ItemLocation::Carried {
        agent: AgentId(agent),
        slot: CarrySlot::Bag,
    }
}

fn shelf(object: ObjectId) -> ItemLocation {
    ItemLocation::InObject { object }
}

fn hand(agent: u32, slot: CarrySlot) -> ItemLocation {
    ItemLocation::Carried {
        agent: AgentId(agent),
        slot,
    }
}

fn loose(room: u32, since: u64) -> ItemLocation {
    ItemLocation::Loose {
        room: PlaceId(room),
        pose: LoosePose::snapped(1.0, 2.0, 90.0),
        since: SimTime(since),
    }
}

fn hash(items: &Items) -> u64 {
    let mut h = StateHasher::default();
    items.hash_into(&mut h);
    h.finish()
}

fn create(good: &str, qty: u32, owner: AccountId, at: ItemLocation) -> ItemChange {
    ItemChange::Create {
        good: good.into(),
        qty,
        owner: Some(owner),
        status: ItemStatus::Owned,
        at,
        reason: CreateReason::Initial,
    }
}

/// Unbezahlt aus der Auslage in die Tasche (wie `TakeGoods` beim
/// Nachfüllen).
fn create_unpaid(good: &str, agent: u32) -> ItemChange {
    ItemChange::Create {
        good: good.into(),
        qty: 1,
        owner: Some(business()),
        status: ItemStatus::Unpaid { display: DISPLAY },
        at: bag(agent),
        reason: CreateReason::Initial,
    }
}

/// Rückgabe: ganzer Posten zurück in die Auslage, Eigentum Betrieb.
fn give_back(item: ItemId) -> ItemChange {
    ItemChange::Move {
        item,
        qty: 1,
        to: shelf(DISPLAY),
        owner: Some(business()),
        status: ItemStatus::Owned,
    }
}

/// Nehmen, Bezahlen, Einlagern, Essen: IDs, Teilen, Zusammenfassen,
/// Indizes und Zähler.
#[test]
fn purchase_cycle_keeps_ids_indices_and_counters() {
    let mut items = Items::default();
    assert_eq!(items.last_id(), 0);
    // Bestand in der Auslage: 3 Brote (ID 1).
    let a = items
        .apply(&[create("bread", 3, business(), shelf(DISPLAY))])
        .unwrap();
    assert_eq!(a.ids, vec![ItemId(1)]);
    // Nehmen teilt ab: der Rest behält ID 1, das genommene Stück ist neu.
    let taken = items
        .apply(&[ItemChange::Move {
            item: ItemId(1),
            qty: 1,
            to: bag(7),
            owner: Some(business()),
            status: ItemStatus::Unpaid { display: DISPLAY },
        }])
        .unwrap()
        .ids[0];
    assert_eq!(taken, ItemId(2));
    assert_eq!(items.get(ItemId(1)).unwrap().qty, 2);
    assert_eq!(items.unpaid_of(AgentId(7), &business()).count(), 1);
    // Bezahlen: gleicher Ort, neuer Eigentümer und Status, gleiche ID.
    let paid = items
        .apply(&[ItemChange::Move {
            item: taken,
            qty: 1,
            to: bag(7),
            owner: Some(household(1)),
            status: ItemStatus::Owned,
        }])
        .unwrap()
        .ids[0];
    assert_eq!(paid, taken);
    assert_eq!(items.unpaid_of(AgentId(7), &business()).count(), 0);
    // Zwei weitere Stück aus leerer Tasche: Nachfüllen in die Tasche.
    let extra = items
        .apply(&[create_unpaid("bread", 7), create_unpaid("bread", 8)])
        .unwrap()
        .ids;
    assert_eq!(extra, vec![ItemId(3), ItemId(4)]);
    // Getragene Posten werden nie zusammengefasst.
    assert_eq!(items.carried_by(AgentId(7)).count(), 2);
    // Rückgabe fasst in der Auslage zusammen: kleinere ID bleibt.
    let back = items.apply(&[give_back(ItemId(3))]).unwrap().ids[0];
    assert_eq!(back, ItemId(1));
    assert_eq!(items.get(ItemId(1)).unwrap().qty, 3);
    assert!(items.get(ItemId(3)).is_none());
    // Einlagern und zur Hälfte essen.
    items
        .apply(&[ItemChange::Move {
            item: paid,
            qty: 1,
            to: shelf(FRIDGE),
            owner: Some(household(1)),
            status: ItemStatus::Owned,
        }])
        .unwrap();
    assert_eq!(
        items
            .in_object(FRIDGE)
            .map(|(id, _)| id)
            .collect::<Vec<_>>(),
        vec![paid]
    );
    items
        .apply(&[ItemChange::Consume { item: paid, qty: 1 }])
        .unwrap();
    assert!(items.in_object(FRIDGE).next().is_none());
    // Wegzug mit dem übrigen unbezahlten Stück (Test des Zählers).
    items
        .apply(&[ItemChange::Depart {
            item: ItemId(4),
            reason: DepartReason::MovingAway,
        }])
        .unwrap();
    let c = items.counters();
    assert_eq!(c.created[&("bread".to_owned(), CreateReason::Initial)], 5);
    assert_eq!(c.consumed["bread"], 1);
    assert_eq!(
        c.departed[&("bread".to_owned(), DepartReason::MovingAway)],
        1
    );
    assert_eq!(items.conservation_gap("bread"), 0);
    assert_eq!(items.conservation_gap("snack"), 0);
    assert_eq!(items.last_id(), 4);
    assert_eq!(items.ownerless_count(), 0);
    assert!(items.check_invariants());
}

/// `DepartPart` (Issue #51): mindert den Posten oder entfernt ihn ganz,
/// zählt den Abgang je Grund und vergibt keine ID.
#[test]
fn depart_part_reduces_or_removes_post() {
    let mut items = Items::default();
    let id = items
        .apply(&[create("bread", 5, business(), shelf(DISPLAY))])
        .unwrap()
        .ids[0];
    let part = |qty| ItemChange::DepartPart {
        item: id,
        qty,
        reason: DepartReason::WalkIn,
    };
    assert_eq!(items.apply(&[part(0)]), Err(ItemError::ZeroQuantity));
    assert_eq!(
        items.apply(&[part(6)]),
        Err(ItemError::NotEnough {
            item: id,
            have: 5,
            want: 6
        })
    );
    assert_eq!(items.apply(&[part(2)]).unwrap().ids, vec![id]);
    assert_eq!(items.get(id).unwrap().qty, 3);
    items.apply(&[part(3)]).unwrap();
    assert!(items.get(id).is_none());
    let c = items.counters();
    assert_eq!(c.departed[&("bread".to_owned(), DepartReason::WalkIn)], 5);
    assert_eq!(items.last_id(), 1);
    assert_eq!(items.conservation_gap("bread"), 0);
    assert!(items.check_invariants());
    assert_eq!(DepartReason::WalkIn.as_str(), "Laufkundschaft");
    assert_ne!(
        DepartReason::WalkIn.hash_tag(),
        DepartReason::MovingAway.hash_tag()
    );
}

/// Alles oder nichts: Ein späterer Fehler im Batch verwirft auch die
/// gültigen Änderungen davor, samt ID-Zähler.
#[test]
fn rejected_batch_changes_nothing() {
    let mut items = Items::default();
    items
        .apply(&[create("bread", 1, business(), shelf(DISPLAY))])
        .unwrap();
    let before = items.clone();
    let cases = [
        (
            vec![create_unpaid("bread", 1), give_back(ItemId(9))],
            ItemError::UnknownItem(ItemId(9)),
        ),
        (
            vec![ItemChange::Consume {
                item: ItemId(1),
                qty: 2,
            }],
            ItemError::NotEnough {
                item: ItemId(1),
                have: 1,
                want: 2,
            },
        ),
        (
            vec![ItemChange::Consume {
                item: ItemId(1),
                qty: 0,
            }],
            ItemError::ZeroQuantity,
        ),
        (
            vec![ItemChange::Create {
                good: "bread".into(),
                qty: 1,
                owner: Some(business()),
                status: ItemStatus::Unpaid { display: DISPLAY },
                at: shelf(DISPLAY),
                reason: CreateReason::Initial,
            }],
            ItemError::UnpaidNotCarried,
        ),
        (
            vec![ItemChange::Move {
                item: ItemId(1),
                qty: 1,
                to: bag(1),
                owner: Some(household(1)),
                status: ItemStatus::Unpaid { display: DISPLAY },
            }],
            ItemError::UnpaidWithoutBusiness,
        ),
        // Ein im Batch entfernter Posten ist danach unbekannt.
        (
            vec![
                ItemChange::Consume {
                    item: ItemId(1),
                    qty: 1,
                },
                give_back(ItemId(1)),
            ],
            ItemError::UnknownItem(ItemId(1)),
        ),
    ];
    for (changes, expected) in cases {
        assert_eq!(items.check(&changes), Err(expected.clone()));
        assert_eq!(items.apply(&changes), Err(expected));
        assert_eq!(items, before);
        assert_eq!(hash(&items), hash(&before));
    }
}

/// Teilt man aus einem Bestand in ein Objekt mit gleichem Posten, entsteht
/// keine neue ID: Der Teil geht direkt im vorhandenen Posten auf.
#[test]
fn split_into_matching_stock_allocates_no_id() {
    let mut items = Items::default();
    items
        .apply(&[
            create("bread", 3, business(), shelf(DISPLAY)),
            create("bread", 1, business(), shelf(FRIDGE)),
        ])
        .unwrap();
    let ids = items
        .apply(&[ItemChange::Move {
            item: ItemId(1),
            qty: 2,
            to: shelf(FRIDGE),
            owner: Some(business()),
            status: ItemStatus::Owned,
        }])
        .unwrap()
        .ids;
    assert_eq!(ids, vec![ItemId(2)]);
    assert_eq!(items.last_id(), 2);
    assert_eq!(items.get(ItemId(1)).unwrap().qty, 1);
    assert_eq!(items.get(ItemId(2)).unwrap().qty, 3);
    // Ganzer Posten in einen gleichen mit größerer ID: die kleinere bleibt.
    let ids = items
        .apply(&[ItemChange::Move {
            item: ItemId(1),
            qty: 1,
            to: shelf(FRIDGE),
            owner: Some(business()),
            status: ItemStatus::Owned,
        }])
        .unwrap()
        .ids;
    assert_eq!(ids, vec![ItemId(1)]);
    assert_eq!(items.get(ItemId(1)).unwrap().qty, 4);
    assert!(items.get(ItemId(2)).is_none());
    assert!(items.check_invariants());
}

/// Ein Teil an denselben Ort mit gleichem Eigentümer und Status geht im
/// Rest auf: keine neue ID, kein zweiter gleicher Posten im Objekt.
#[test]
fn partial_move_into_own_object_changes_nothing() {
    let mut items = Items::default();
    items
        .apply(&[create("bread", 2, business(), shelf(DISPLAY))])
        .unwrap();
    let before = items.clone();
    let ids = items
        .apply(&[ItemChange::Move {
            item: ItemId(1),
            qty: 1,
            to: shelf(DISPLAY),
            owner: Some(business()),
            status: ItemStatus::Owned,
        }])
        .unwrap()
        .ids;
    assert_eq!(ids, vec![ItemId(1)]);
    assert_eq!(items, before);
    // Mit anderem Eigentümer ist es ein eigener Posten (neue ID).
    let ids = items
        .apply(&[ItemChange::Move {
            item: ItemId(1),
            qty: 1,
            to: shelf(DISPLAY),
            owner: Some(household(1)),
            status: ItemStatus::Owned,
        }])
        .unwrap()
        .ids;
    assert_eq!(ids, vec![ItemId(2)]);
    assert!(items.check_invariants());
}

/// Ganzer Posten nach `to`, bezahlt, Eigentümer `owner`.
fn carry(item: ItemId, to: ItemLocation, owner: Option<AccountId>) -> ItemChange {
    ItemChange::Move {
        item,
        qty: 1,
        to,
        owner,
        status: ItemStatus::Owned,
    }
}

/// Issue #79: Lose Gegenstände liegen im Index ihres Raums, bleiben auch bei
/// gleichem Typ und Eigentümer getrennt und behalten beim Ablegen und
/// Aufheben ganzer Posten ihre ID.
#[test]
fn loose_items_are_indexed_by_room_and_never_merged() {
    let mut items = Items::default();
    let home = household(1);
    items
        .apply(&[
            create("bread", 1, home.clone(), loose(5, 10)),
            create("bread", 1, home.clone(), loose(5, 10)),
            create("bread", 3, home.clone(), bag(1)),
        ])
        .unwrap();
    let in_room = |items: &Items, room| -> Vec<ItemId> {
        items.loose_in(PlaceId(room)).map(|(id, _)| id).collect()
    };
    assert_eq!(in_room(&items, 5), vec![ItemId(1), ItemId(2)]);
    // Ein Stück aus der Tasche ablegen teilt ab.
    let dropped = items
        .apply(&[carry(ItemId(3), loose(4, 20), Some(home.clone()))])
        .unwrap()
        .ids[0];
    assert_eq!(dropped, ItemId(4));
    assert_eq!(items.get(ItemId(3)).unwrap().qty, 2);
    let rooms: Vec<_> = items.loose_rooms().collect();
    assert_eq!(rooms, vec![(PlaceId(4), 1), (PlaceId(5), 2)]);
    // Aufheben behält die ID; der leere Raum verschwindet aus dem Index.
    let to = hand(2, CarrySlot::RightHand);
    let taken = items.apply(&[carry(dropped, to, Some(home))]).unwrap().ids[0];
    assert_eq!(taken, dropped);
    assert!(in_room(&items, 4).is_empty());
    assert_eq!(items.loose_rooms().count(), 1);
    assert_eq!(items.conservation_gap("bread"), 0);
    assert!(items.check_invariants());
}

/// Eigentum aufgeben ändert nur den Eigentümer. Lose zählt der Posten nicht
/// als herrenlose Ware, in einem Objekt schon.
#[test]
fn disown_keeps_id_place_and_since() {
    let mut items = Items::default();
    items
        .apply(&[
            create("bread", 1, household(1), loose(5, 10)),
            create("bread", 2, household(1), shelf(FRIDGE)),
        ])
        .unwrap();
    for id in [ItemId(1), ItemId(2)] {
        let before = items.get(id).unwrap().clone();
        let ids = items.apply(&[loose::disown(id, &before)]).unwrap().ids;
        assert_eq!(ids, vec![id]);
        let after = items.get(id).unwrap().clone();
        assert_eq!(
            after,
            Item {
                owner: None,
                ..before
            }
        );
    }
    assert_eq!(items.ownerless_count(), 1);
    assert_eq!(items.last_id(), 2);
}

/// Herrenlose Posten in einem Objekt bleiben getrennt, eigene gleicher Art
/// werden zusammengefasst.
#[test]
fn ownerless_items_in_objects_are_never_merged() {
    let mut items = Items::default();
    let ownerless = |at| ItemChange::Create {
        good: "bread".into(),
        qty: 1,
        owner: None,
        status: ItemStatus::Owned,
        at,
        reason: CreateReason::Initial,
    };
    items
        .apply(&[
            ownerless(shelf(DISPLAY)),
            ownerless(shelf(DISPLAY)),
            create("bread", 1, household(1), bag(1)),
        ])
        .unwrap();
    let ids = items
        .apply(&[carry(ItemId(3), shelf(DISPLAY), None)])
        .unwrap()
        .ids;
    assert_eq!(ids, vec![ItemId(3)]);
    assert_eq!(items.in_object(DISPLAY).count(), 3);
    assert_eq!(items.ownerless_count(), 3);
    assert!(items.check_invariants());
}

/// Lose und in der Hand liegt nur ein einzelnes Stück; unbezahlte Ware nie
/// lose. Ein Handplatz trägt einen Posten, beide Hände schließen die
/// einzelnen aus. Abgelehnt ändert nichts.
#[test]
fn hands_and_loose_places_take_single_items() {
    use CarrySlot::{BothHands, LeftHand, RightHand};
    let home = household(1);
    let put = |qty, at| create("bread", qty, home.clone(), at);
    let mut items = Items::default();
    items
        .apply(&[put(1, hand(1, RightHand)), put(3, bag(1))])
        .unwrap();
    let before = items.clone();
    let occupied = |slot| ItemError::HandOccupied {
        agent: AgentId(1),
        slot,
    };
    let cases = [
        (vec![put(2, loose(5, 0))], ItemError::NotSingle),
        (vec![put(2, hand(2, LeftHand))], ItemError::NotSingle),
        (
            vec![ItemChange::Move {
                item: ItemId(2),
                qty: 2,
                to: hand(1, LeftHand),
                owner: Some(home.clone()),
                status: ItemStatus::Owned,
            }],
            ItemError::NotSingle,
        ),
        (vec![put(1, hand(1, RightHand))], occupied(RightHand)),
        (vec![put(1, hand(1, BothHands))], occupied(BothHands)),
        (
            vec![put(1, hand(1, LeftHand)), put(1, hand(1, LeftHand))],
            occupied(LeftHand),
        ),
        (
            vec![ItemChange::Create {
                good: "bread".into(),
                qty: 1,
                owner: Some(business()),
                status: ItemStatus::Unpaid { display: DISPLAY },
                at: loose(5, 0),
                reason: CreateReason::Initial,
            }],
            ItemError::UnpaidNotCarried,
        ),
    ];
    for (changes, expected) in cases {
        assert_eq!(items.check(&changes), Err(expected.clone()));
        assert_eq!(items.apply(&changes), Err(expected));
        assert_eq!(items, before);
    }
    // Die andere Hand und fremde Hände sind frei.
    items
        .apply(&[put(1, hand(1, LeftHand)), put(1, hand(2, BothHands))])
        .unwrap();
}

/// Es zählt der Endzustand des Batches: Ein Stück geht, ein anderes kommt an
/// denselben Handplatz, egal in welcher Reihenfolge.
#[test]
fn hand_rule_looks_at_the_end_of_the_batch() {
    let home = household(1);
    let right = hand(1, CarrySlot::RightHand);
    let mut items = Items::default();
    items
        .apply(&[create("bread", 1, home.clone(), right)])
        .unwrap();
    let rest = |good: &str| ItemChange::Create {
        good: good.into(),
        qty: 1,
        owner: Some(home.clone()),
        status: ItemStatus::Owned,
        at: right,
        reason: CreateReason::Remains,
    };
    let eat = |id| ItemChange::Consume {
        item: ItemId(id),
        qty: 1,
    };
    items.apply(&[eat(1), rest("snack")]).unwrap();
    assert_eq!(items.last_id(), 2);
    items.apply(&[rest("bread"), eat(2)]).unwrap();
    let held: Vec<_> = items.carried_by(AgentId(1)).map(|(id, _)| id).collect();
    assert_eq!(held, vec![ItemId(3)]);
    let created = &items.counters().created;
    assert_eq!(created[&("snack".to_owned(), CreateReason::Remains)], 1);
    assert_eq!(items.conservation_gap("bread"), 0);
    assert_eq!(items.conservation_gap("snack"), 0);
}

#[test]
fn loose_pose_snaps_to_centimetres_and_degrees() {
    let pose = LoosePose::snapped(1.234, -0.006, 359.6);
    assert_eq!((pose.x_cm, pose.y_cm, pose.yaw_deg), (123, -1, 0));
    let pose = LoosePose::snapped(0.0, 0.0, -90.4);
    assert_eq!(pose.yaw_deg, 270);
}

/// Kennungen und Texte der Gründe und Plätze aus #79.
#[test]
fn item_enum_tags_are_stable() {
    assert_eq!(CreateReason::Remains.hash_tag(), 6);
    assert_eq!(DepartReason::Disposal.hash_tag(), 3);
    assert_eq!(DepartReason::Wholesale.hash_tag(), 4);
    assert_eq!(DepartReason::Disposal.as_str(), "Entsorgung");
    assert_eq!(DepartReason::Wholesale.as_str(), "Großhandel");
    assert_eq!(loose(1, 0).hash_tag(), 2);
    let slots = [
        CarrySlot::Bag,
        CarrySlot::LeftHand,
        CarrySlot::RightHand,
        CarrySlot::BothHands,
    ];
    assert_eq!(slots.map(CarrySlot::hash_tag), [0, 1, 2, 3]);
}

/// Der ID-Zähler endet vor dem für die Schätzung reservierten Wert.
#[test]
#[should_panic(expected = "ItemId-Zähler erschöpft")]
fn id_counter_never_reaches_estimated() {
    let mut items = Items::default();
    *items.raw_mut().0 = u32::MAX - 1;
    let _ = items.apply(&[create_unpaid("bread", 1)]);
}

#[test]
fn return_cause_text_and_tags() {
    assert_eq!(
        ReturnCause::Aborted(AbortReason::Impatience).as_str(),
        "Ungeduld"
    );
    assert_eq!(ReturnCause::AgentRemoved.as_str(), "Wegzug");
    assert_eq!(
        ReturnCause::TaskEnded.as_str(),
        "Task ohne Bezahlung beendet"
    );
    assert_eq!(ReturnCause::TaskEnded.hash_tag(), 2);
}

// ---------------------------------------------------------------------------
// Modell-proptest
// ---------------------------------------------------------------------------

const GOODS: [&str; 2] = ["bread", "snack"];

/// Zufällige Änderung über kleine Wertebereiche, damit Verweise auf
/// vorhandene und fehlende Posten, Zusammenfassen und Fehler vorkommen.
fn arb_change() -> impl Strategy<Value = ItemChange> {
    let owner = prop_oneof![
        Just(None),
        Just(Some(business())),
        (1u32..3).prop_map(|n| Some(household(n))),
    ];
    let status = prop_oneof![
        3 => Just(ItemStatus::Owned),
        1 => Just(ItemStatus::Unpaid { display: DISPLAY }),
    ];
    let location = prop_oneof![
        2 => (1u32..3).prop_map(bag),
        2 => prop_oneof![Just(DISPLAY), Just(FRIDGE)].prop_map(shelf),
        1 => (
            1u32..3,
            prop_oneof![
                Just(CarrySlot::LeftHand),
                Just(CarrySlot::RightHand),
                Just(CarrySlot::BothHands),
            ],
        )
            .prop_map(|(agent, slot)| hand(agent, slot)),
        1 => (1u32..3, 0u64..2).prop_map(|(room, since)| loose(room, since)),
    ];
    // Meist vorhandene IDs, selten unbekannte (0 und größer als `last_id`).
    let item = prop_oneof![
        6 => (1u32..7).prop_map(ItemId),
        1 => (0u32..12).prop_map(ItemId),
    ];
    // Meist gültige Mengen, selten 0; oft 1 für lose und Hand.
    let qty = prop_oneof![1 => Just(0u32), 4 => Just(1u32), 4 => 1u32..4];
    prop_oneof![
        3 => (
            0usize..2,
            qty.clone(),
            owner.clone(),
            status.clone(),
            location.clone()
        )
            .prop_map(|(g, qty, owner, status, at)| ItemChange::Create {
                good: GOODS[g].into(),
                qty,
                owner,
                status,
                at,
                reason: CreateReason::Initial,
            }),
        3 => (item.clone(), qty.clone(), location, owner, status).prop_map(
            |(item, qty, to, owner, status)| ItemChange::Move {
                item,
                qty,
                to,
                owner,
                status,
            }
        ),
        1 => (item.clone(), qty.clone()).prop_map(|(item, qty)| ItemChange::Consume { item, qty }),
        1 => item.clone().prop_map(|item| ItemChange::Depart {
            item,
            reason: DepartReason::MovingAway,
        }),
        1 => (item, qty).prop_map(|(item, qty)| ItemChange::DepartPart {
            item,
            qty,
            reason: DepartReason::WalkIn,
        }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Abnahme #49 (Entwurf 10.1, `prop_items_apply`): `apply` ist alles
    /// oder nichts (bei `Err` Zustand und Hash gleich), `check` sagt dasselbe
    /// voraus, die Indizes gleichen dem Neuaufbau, die Erhaltung hält je
    /// Warentyp, und eine ID wird nie wiederverwendet. Lose, getragene und
    /// herrenlose Posten werden nie zusammengefasst (Issue #79).
    #[test]
    fn prop_items_apply(
        batches in proptest::collection::vec(
            proptest::collection::vec(arb_change(), 1..4),
            1..40,
        ),
    ) {
        let mut items = Items::default();
        let mut ever: BTreeSet<ItemId> = BTreeSet::new();
        for batch in &batches {
            let before = items.clone();
            let predicted = items.check(batch);
            let result = items.apply(batch);
            prop_assert_eq!(predicted.is_ok(), result.is_ok());
            match result {
                Err(e) => {
                    prop_assert_eq!(predicted, Err(e));
                    prop_assert_eq!(&items, &before);
                    prop_assert_eq!(hash(&items), hash(&before));
                }
                Ok(applied) => {
                    prop_assert_eq!(applied.ids.len(), batch.len());
                    prop_assert!(items.last_id() >= before.last_id());
                    for (change, id) in batch.iter().zip(&applied.ids) {
                        if let ItemChange::Create { owner, at, .. } = change
                            && (owner.is_none() || !matches!(at, ItemLocation::InObject { .. }))
                        {
                            prop_assert!(id.raw() > before.last_id(), "zusammengefasst");
                        }
                    }
                    for (id, _) in items.iter() {
                        if before.get(id).is_none() {
                            prop_assert!(!ever.contains(&id), "{id} wiederverwendet");
                            prop_assert!(id.raw() > before.last_id());
                        }
                    }
                }
            }
            prop_assert!(items.check_invariants());
            for good in GOODS {
                prop_assert_eq!(items.conservation_gap(good), 0);
            }
            ever.extend(items.iter().map(|(id, _)| id));
        }
    }

    /// Entwurf 1.3: Rückgaben im selben Tick hängen nicht von ihrer
    /// Reihenfolge ab (Abbrüche laufen nach `CallKey` oder beim Wegzug, nicht
    /// nach `AgentId`). Dieselben Rückgaben in permutierter Reihenfolge, je
    /// als eigener Aufruf, ergeben denselben Zustand und Hash.
    #[test]
    fn prop_returns_are_order_independent(
        stock in 0u32..3,
        carriers in proptest::collection::vec(1u32..5, 1..7),
        seed in any::<u64>(),
    ) {
        let mut base = Items::default();
        if stock > 0 {
            base.apply(&[create("bread", stock, business(), shelf(DISPLAY))]).unwrap();
        }
        let taken: Vec<ItemId> = carriers
            .iter()
            .map(|agent| base.apply(&[create_unpaid("bread", *agent)]).unwrap().ids[0])
            .collect();
        let run = |order: &[ItemId]| {
            let mut items = base.clone();
            for id in order {
                items.apply(&[give_back(*id)]).unwrap();
            }
            items
        };
        let reference = run(&taken);
        let mut shuffled = taken.clone();
        // Deterministische Permutation aus dem Seed (Fisher-Yates).
        let mut x = seed;
        for i in (1..shuffled.len()).rev() {
            x = crate::determinism::splitmix64(x);
            shuffled.swap(i, (x % (i as u64 + 1)) as usize);
        }
        let permuted = run(&shuffled);
        prop_assert_eq!(&permuted, &reference);
        prop_assert_eq!(hash(&permuted), hash(&reference));
        // Alles liegt als ein Posten mit der kleinsten ID in der Auslage.
        let shelf_posts: Vec<_> = reference.in_object(DISPLAY).collect();
        prop_assert_eq!(shelf_posts.len(), 1);
        let smallest = taken.iter().copied().chain((stock > 0).then_some(ItemId(1))).min();
        prop_assert_eq!(Some(shelf_posts[0].0), smallest);
        prop_assert_eq!(shelf_posts[0].1.qty, stock + carriers.len() as u32);
    }
}

/// Ein loser Gegenstand steht im Zustands-Hash, liegt mit gültiger Pose im
/// Raum, und ein Binding auf ihn hat dessen Ort.
#[test]
fn loose_item_in_the_world_has_a_place() {
    use crate::tasks::{Binding, binding_place};
    use crate::test_support::{place, registry};
    let mut sim = crate::SimWorld::new(3, &registry());
    let bath = place(&sim, "apt_1_bath");
    let before = sim.state_hash();
    let id = sim.place_loose_for_test("bread", None, bath, SimTime(0));
    assert_ne!(sim.state_hash(), before);
    let world = sim.world();
    assert_eq!(binding_place(world, Binding::Item(id)), Some(bath));
    let items = world.resource::<Items>();
    assert_eq!(items.loose_in(bath).count(), 1);
    assert_eq!(items.ownerless_count(), 0);
    assert_eq!(items.conservation_gap("bread"), 0);
    assert_eq!(world_invariant_violations(world), Vec::<String>::new());
}
