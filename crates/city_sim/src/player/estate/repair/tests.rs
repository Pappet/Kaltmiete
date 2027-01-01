//! Der Spieler entscheidet über Mängel in Haus C, das ihm gehört.

use super::super::tests::{Buyer, landlord};
use super::*;
use crate::ai::{PlaceIndex, agent_access};
use crate::goods::{CarrySlot, CreateReason, ItemChange, ItemLocation, ItemStatus, Items};
use crate::objects::InteractionError;
use crate::player::tests::{registry, stand_in};
use crate::player::{GigBoard, GigKind, MessageKind};
use crate::population::object_id;
use crate::test_support::place;
use city_content::Registry;
use city_core::{FlowCategory, Intent};

const RADIATOR: &str = "c_flat_1_radiator";
/// In der Wohnung, die leer steht.
const EMPTY: &str = "c_flat_3_radiator";
const REPAIR: &str = "repair.radiator";
/// Anfahrt 35 €, 45 Minuten zu 48 €, Ersatzteil 8 €.
const PRICE: Money = Money(7_900);
const MINUTE: u64 = SimTime::TICKS_PER_MINUTE;

fn object(key: &str) -> ObjectId {
    object_id("mini", key)
}

impl Buyer {
    /// Trifft die Entscheidung und liefert die Antwort darauf.
    fn decide(&mut self, key: &str, by: RepairBy) -> Result<(), RepairError> {
        self.sim.drain_player_events();
        let object = object(key);
        let intent = Intent::DecideRepair { object, by };
        self.sim.push_intent(self.sim.now(), intent).unwrap();
        self.sim.step();
        let events = self.sim.drain_player_events();
        let answer = events.iter().find_map(|e| match e.kind {
            PlayerEventKind::RepairDecided { by: got } => {
                assert_eq!((got, e.object), (by, object));
                Some(Ok(()))
            }
            PlayerEventKind::RepairRejected(error) => Some(Err(error)),
            _ => None,
        });
        answer.expect("eine Antwort")
    }

    fn state(&self, key: &str) -> Option<RepairState> {
        let all = self.sim.player_house_defects();
        let found = all.into_iter().find(|d| d.object == object(key));
        found.map(|d| d.state)
    }

    fn may_enter(&self, key: &str) -> bool {
        let world = self.sim.world();
        let access = agent_access(world, self.entity);
        world
            .resource::<PlaceIndex>()
            .can_enter(place(&self.sim, key), &access)
    }

    /// Werkzeug in die Hand und ein Ersatzteil in die Tasche, wie nach dem Kauf im Kiosk.
    pub(crate) fn equip(&mut self) {
        let owner = self.account();
        let agent = self.sim.player().unwrap();
        let give = |good: &str, slot| ItemChange::Create {
            good: good.into(),
            qty: 1,
            owner: Some(owner.clone()),
            status: ItemStatus::Owned,
            at: ItemLocation::Carried { agent, slot },
            reason: CreateReason::Delivery,
        };
        let changes = [
            give("tools", CarrySlot::RightHand),
            give("spare_parts", CarrySlot::Bag),
        ];
        let mut items = self.sim.world_mut().resource_mut::<Items>();
        items.apply(&changes).unwrap();
    }

    fn goods(&self) -> Vec<String> {
        let carried = self.sim.player_carried();
        carried.into_iter().map(|c| c.good).collect()
    }

    fn blocked(&self, key: &str, interaction: &str) -> Option<Option<InteractionError>> {
        let options = self.sim.player_options(object(key));
        let option = options.into_iter().find(|o| o.interaction == interaction);
        option.map(|o| o.blocked)
    }

    fn choose_at(&mut self, key: &str, interaction: &str) {
        let intent = Intent::ChooseInteraction {
            object: object(key),
            interaction: interaction.into(),
        };
        self.sim.push_intent(self.sim.now(), intent).unwrap();
        self.sim.step();
    }

    /// Nimmt sich die Heizung vor und steht mitten in der Reparatur.
    pub(crate) fn repairing(&mut self) {
        self.break_and_report(RADIATOR);
        self.decide(RADIATOR, RepairBy::Myself).unwrap();
        self.equip();
        stand_in(&mut self.sim, "c_flat_1_living");
        self.sim.step();
        self.choose_at(RADIATOR, REPAIR);
        assert!(self.busy(), "{:?}", self.blocked(RADIATOR, REPAIR));
    }

    /// Ort und Art der Post zu Mängeln im Haus: kaputt oder repariert.
    fn letters(&self) -> Vec<(PlaceId, bool)> {
        let all = self.sim.player_messages();
        all.filter_map(|m| match m.kind {
            MessageKind::HouseDefect { place, .. } => Some((place, false)),
            MessageKind::HouseRepaired { place, .. } => Some((place, true)),
            _ => None,
        })
        .collect()
    }
}

/// Mitten in der eigenen Reparatur, und mit einem Auftrag, der noch wartet; für die Tests der
/// Speicherstände.
pub(crate) fn repairing_and_ordered(registry: &Registry) -> (SimWorld, SimWorld) {
    let mut own = landlord(registry, 20_000);
    own.repairing();
    let mut ordered = landlord(registry, 20_000);
    ordered.break_and_report(RADIATOR);
    ordered.decide(RADIATOR, RepairBy::Craftsman).unwrap();
    (own.sim, ordered.sim)
}

/// Erst die Entscheidung öffnet die Wohnung, und nur für die Reparatur. Sie braucht Werkzeug und
/// verbraucht ein Ersatzteil, kostet sonst nichts, und danach ist die Tür wieder zu.
#[test]
fn selbst_reparieren() {
    let registry = registry();
    let mut b = landlord(&registry, 5_000);
    b.break_and_report(RADIATOR);
    let living = place(&b.sim, "c_flat_1_living");
    assert_eq!(b.letters(), [(living, false)]);
    let open = RepairState::Open { price: Some(PRICE) };
    assert_eq!(b.state(RADIATOR), Some(open));
    assert!(!b.may_enter("c_flat_1_living"));
    assert_eq!(b.blocked(RADIATOR, REPAIR), None);

    assert_eq!(b.decide(RADIATOR, RepairBy::Myself), Ok(()));
    let mine = RepairState::Myself { price: Some(PRICE) };
    assert_eq!(b.state(RADIATOR), Some(mine));
    assert!(b.may_enter("c_flat_1_living"));
    assert!(!b.may_enter("c_flat_2_living"));
    stand_in(&mut b.sim, "c_flat_1_living");
    b.sim.step();
    let no_tools = InteractionError::ConditionFailed(Condition::InventoryHasTag("toolbox".into()));
    assert_eq!(b.blocked(RADIATOR, REPAIR), Some(Some(no_tools)));
    // Das Sofa der Mieter ist nichts für ihn.
    let sofa = b.sim.player_options(object("c_flat_1_sofa"));
    assert!(!sofa.is_empty() && sofa.iter().all(|o| o.blocked.is_some()));

    b.equip();
    assert_eq!(b.blocked(RADIATOR, REPAIR), Some(None));
    // Abgebrochen bleibt alles, wie es war.
    b.choose_at(RADIATOR, REPAIR);
    b.until(b.sim.now() + 10 * MINUTE);
    b.sim
        .push_intent(b.sim.now(), Intent::AbortInteraction)
        .unwrap();
    b.sim.step();
    assert!(!b.busy());
    assert_eq!((b.goods().len(), b.state(RADIATOR)), (2, Some(mine)));

    let before = b.funds();
    b.choose_at(RADIATOR, REPAIR);
    while b.busy() {
        b.sim.step();
    }
    assert_eq!(b.state(RADIATOR), None);
    assert_eq!(b.goods(), ["tools"]);
    assert_eq!(b.funds(), before);
    // Hinaus kommt er, hinein nicht mehr.
    stand_in(&mut b.sim, "c_stairs_1");
    b.sim.step();
    assert!(!b.may_enter("c_flat_1_living"));
    assert!(b.sim.player_house().unwrap().own_repair.is_none());
    // Was er selbst gemacht hat, schreibt ihm niemand.
    assert_eq!(b.letters(), [(living, false)]);
    b.conserved();
}

/// Alle Reparaturen des Handwerkers gehen auch von Hand, auch am Herd, für den es keinen
/// Gelegenheitsjob gibt.
#[test]
fn jeder_mangel_geht_selbst() {
    let registry = registry();
    let mut b = landlord(&registry, 0);
    for (key, room, interaction) in [
        ("c_flat_1_stove", "c_flat_1_living", "repair.stove"),
        ("c_flat_1_faucet", "c_flat_1_living", "repair.faucet"),
        ("c_flat_1_bed_1", "c_flat_1_bedroom", "repair.bed"),
    ] {
        b.break_and_report(key);
        b.decide(key, RepairBy::Myself).unwrap();
        stand_in(&mut b.sim, room);
        b.sim.step();
        b.equip_part(key == "c_flat_1_stove");
        b.choose_at(key, interaction);
        assert!(b.busy(), "{key}: {:?}", b.blocked(key, interaction));
        while b.busy() {
            b.sim.step();
        }
        assert_eq!(b.state(key), None, "{key}");
    }
    b.conserved();
}

impl Buyer {
    /// Ein Ersatzteil, beim ersten Mal mit Werkzeug.
    fn equip_part(&mut self, tools: bool) {
        if tools {
            return self.equip();
        }
        let change = ItemChange::Create {
            good: "spare_parts".into(),
            qty: 1,
            owner: Some(self.account()),
            status: ItemStatus::Owned,
            at: ItemLocation::Carried {
                agent: self.sim.player().unwrap(),
                slot: CarrySlot::Bag,
            },
            reason: CreateReason::Delivery,
        };
        let mut items = self.sim.world_mut().resource_mut::<Items>();
        items.apply(&[change]).unwrap();
    }
}

/// Der Handwerker kommt auch ohne Geld auf dem Konto und schreibt danach eine Rechnung. Sie ist die
/// einzige Post dazu, und bis er zahlt, ist nichts gebucht.
#[test]
fn handwerker_beauftragen() {
    let registry = registry();
    let mut b = landlord(&registry, 0);
    b.break_and_report(RADIATOR);
    b.decide(RADIATOR, RepairBy::Craftsman).unwrap();
    assert_eq!(
        b.decide(RADIATOR, RepairBy::Craftsman),
        Err(RepairError::AlreadyOrdered)
    );
    let spent = |b: &Buyer| b.sim.ledger().outflow(FlowCategory::CraftServices);
    let before = spent(&b);
    while b.state(RADIATOR).is_some() {
        b.until(b.sim.now() + 30 * MINUTE);
        assert!(b.sim.now() < SimTime::at(5, 0, 0));
    }
    assert_eq!(spent(&b), before);
    let (_, bill) = b.sim.player_bills().next().expect("eine Rechnung");
    assert_eq!((bill.amount, bill.open), (PRICE, PRICE));
    let living = place(&b.sim, "c_flat_1_living");
    assert_eq!(b.letters(), [(living, false)]);
    let last = b.sim.player_messages().next_back().unwrap();
    assert!(matches!(
        last.kind,
        MessageKind::RepairBill { amount: PRICE, .. }
    ));
    b.conserved();
}

/// Solange kein Handwerker zugeteilt ist, darf er es sich kostenlos anders überlegen, hin und
/// zurück. Danach nicht mehr.
#[test]
fn umentscheiden() {
    let registry = registry();
    let mut b = landlord(&registry, 20_000);
    b.break_and_report(RADIATOR);
    b.decide(RADIATOR, RepairBy::Craftsman).unwrap();
    assert!(!b.may_enter("c_flat_1_living"));
    b.decide(RADIATOR, RepairBy::Myself).unwrap();
    assert!(b.may_enter("c_flat_1_living"));
    assert!(b.sim.craft_jobs().active.is_empty());
    // Höchstens ein Vorhaben: Das neue ersetzt das alte.
    b.break_and_report("c_flat_2_stove");
    b.decide("c_flat_2_stove", RepairBy::Myself).unwrap();
    assert!(matches!(b.state(RADIATOR), Some(RepairState::Open { .. })));
    assert!(!b.may_enter("c_flat_1_living") && b.may_enter("c_flat_2_living"));

    b.decide(RADIATOR, RepairBy::Craftsman).unwrap();
    while !matches!(
        b.state(RADIATOR),
        Some(RepairState::Ordered { fixed: true, .. })
    ) {
        b.until(b.sim.now() + 5 * MINUTE);
        assert!(b.sim.now() < SimTime::at(4, 0, 0));
    }
    let late = b.decide(RADIATOR, RepairBy::Myself);
    assert_eq!(late, Err(RepairError::AlreadyOrdered));
    assert_eq!(b.funds(), Money(20_000));
}

/// Entscheiden kann er nur über Mängel in seinem Haus, von denen er weiß.
#[test]
fn nur_bekannte_maengel_im_eigenen_haus() {
    let registry = registry();
    let mut b = landlord(&registry, 20_000);
    for key in [RADIATOR, EMPTY, "a_flat_3_radiator"] {
        assert!(b.sim.fail_object_for_test(object(key)));
        assert_eq!(
            b.decide(key, RepairBy::Myself),
            Err(RepairError::NoDefect),
            "{key}"
        );
    }
    assert_eq!(b.letters(), []);
}

/// Seine leere Wohnung darf er jederzeit betreten, eine vermietete nicht. Den Mangel dort meldet
/// keine Post: Er sieht ihn erst im selben Raum, und danach weiß er davon.
#[test]
fn mangel_in_der_leeren_wohnung_entdecken() {
    let registry = registry();
    let mut b = landlord(&registry, 20_000);
    assert!(b.may_enter("c_flat_3_living") && b.may_enter("c_flat_3_bedroom"));
    assert!(!b.may_enter("c_flat_1_living"));
    assert!(b.sim.fail_object_for_test(object(EMPTY)));
    b.until(b.sim.now() + SimTime::TICKS_PER_DAY);
    let found = |b: &mut Buyer| {
        let events = b.sim.drain_player_events();
        let found = events
            .iter()
            .filter(|e| e.kind == PlayerEventKind::DefectFound);
        found.map(|e| e.object).collect::<Vec<_>>()
    };
    b.sim.drain_player_events();
    // Nebenan sieht er es nicht, und benutzen darf er dort nichts.
    stand_in(&mut b.sim, "c_flat_3_bedroom");
    b.sim.step();
    assert_eq!((found(&mut b), b.state(EMPTY)), (vec![], None));
    let bed = b.sim.player_options(object("c_flat_3_bed_1"));
    assert!(!bed.is_empty() && bed.iter().all(|o| o.blocked.is_some()));
    stand_in(&mut b.sim, "c_flat_3_living");
    b.sim.step();
    assert_eq!(found(&mut b), [object(EMPTY)]);
    assert!(matches!(b.state(EMPTY), Some(RepairState::Open { .. })));
    // Danach weiß er es, auch von draußen, und hört es nicht noch einmal.
    stand_in(&mut b.sim, "c_stairs_1");
    b.sim.step();
    stand_in(&mut b.sim, "c_flat_3_living");
    b.sim.step();
    assert_eq!(found(&mut b), []);
    b.decide(EMPTY, RepairBy::Myself).unwrap();
    assert_eq!(b.letters(), []);
    // Steht er schon da, sieht er es mit dem nächsten 5-Minuten-Takt.
    let stove = object("c_flat_3_stove");
    assert!(b.sim.fail_object_for_test(stove));
    b.until(b.sim.now() + 6 * MINUTE);
    assert_eq!(found(&mut b), [stove]);
    // Nach der Rückgabe ist die Tür zu, hinaus darf er.
    let now = b.sim.now();
    super::super::give_back(b.sim.world_mut(), now);
    assert!(b.may_enter("c_stairs_1"));
    stand_in(&mut b.sim, "c_stairs_1");
    b.sim.step();
    assert!(!b.may_enter("c_flat_3_living"));
}

/// Tut er nichts, bestellt niemand. Der Autopilot bestellt, sobald das Geld reicht, auch für das, was er sich vorgenommen hat.
#[test]
fn autopilot_bestellt_wenn_geld_da_ist() {
    let registry = registry();
    let mut b = landlord(&registry, PRICE.cents() - 1);
    b.break_and_report(RADIATOR);
    b.decide(RADIATOR, RepairBy::Myself).unwrap();
    b.until(SimTime::at(3, 12, 0));
    assert!(matches!(
        b.state(RADIATOR),
        Some(RepairState::Myself { .. })
    ));
    b.sim
        .push_intent(b.sim.now(), Intent::SetAutopilot(true))
        .unwrap();
    b.set_funds(PRICE - Money(1));
    b.until(b.sim.now() + 6 * MINUTE);
    assert!(matches!(
        b.state(RADIATOR),
        Some(RepairState::Myself { .. })
    ));
    // Ein paar Euro mehr, denn im Autopilot kauft er auch ein.
    b.set_funds(Money(2_000) + PRICE);
    b.until(b.sim.now() + 5 * MINUTE);
    let state = b.state(RADIATOR);
    assert!(
        matches!(state, Some(RepairState::Ordered { .. })),
        "{state:?}"
    );
    assert!(b.sim.player_house().unwrap().own_repair.is_none());
}

/// Geht das Haus mitten in der Reparatur zurück, hört er auf und behält das Ersatzteil. Sein
/// wartender Auftrag ist weg, und der Verkäufer bestellt nach seiner Frist auf eigene Rechnung.
#[test]
fn rueckgabe_mitten_in_der_reparatur() {
    let registry = registry();
    let mut b = landlord(&registry, 20_000);
    b.repairing();
    b.break_and_report("c_flat_2_radiator");
    b.decide("c_flat_2_radiator", RepairBy::Craftsman).unwrap();
    assert!(b.busy());
    let now = b.sim.now();
    super::super::give_back(b.sim.world_mut(), now);
    assert!(!b.busy());
    assert_eq!(b.goods().len(), 2);
    stand_in(&mut b.sim, "c_stairs_1");
    b.sim.step();
    assert!(!b.may_enter("c_flat_1_living"));
    assert!(b.sim.craft_jobs().active.is_empty());
    assert_eq!(b.sim.player_house_defects(), []);
    assert_eq!(
        b.decide(RADIATOR, RepairBy::Myself),
        Err(RepairError::NoDefect)
    );
    b.until(now + 20 * SimTime::TICKS_PER_HOUR + 10 * MINUTE);
    let payers: Vec<_> = b.sim.craft_jobs().active.values().collect();
    let payers: Vec<_> = payers.iter().map(|j| j.payer.to_string()).collect();
    assert_eq!(payers.len(), 2, "{payers:?}");
    assert!(
        payers.iter().all(|p| p.contains("landlord_c")),
        "{payers:?}"
    );
    b.conserved();
}

/// Die Rückgabe zieht nur Aufträge für das Haus zurück. Was er als Mieter für seine eigene Wohnung
/// bestellt hat, bleibt beauftragt.
#[test]
fn rueckgabe_laesst_den_auftrag_der_mietwohnung() {
    let registry = registry();
    let mut b = landlord(&registry, 50_000);
    b.break_and_report(RADIATOR);
    b.decide(RADIATOR, RepairBy::Craftsman).unwrap();
    let home = object("a_flat_2_faucet");
    assert!(b.sim.fail_object_for_test(home));
    let now = b.sim.now();
    let request = OrderRequest {
        object: home,
        payer: b.account(),
        origin: JobOrigin::Task(b.sim.player().unwrap()),
        defect: None,
    };
    craft::place_order(b.sim.world_mut(), request, now).unwrap();
    super::super::give_back(b.sim.world_mut(), now);
    let jobs = b.sim.craft_jobs().active.values();
    let left: Vec<_> = jobs.map(|j| (j.object, j.payer.clone())).collect();
    assert_eq!(left, [(home, b.account())]);
}

/// Ein Gelegenheitsjob und ein Vorhaben im eigenen Haus stören sich nicht, und mit dem Job
/// repariert er nicht auf eigene Kosten.
#[test]
fn neben_dem_gelegenheitsjob() {
    let registry = registry();
    let mut b = landlord(&registry, 20_000);
    let job = b.break_and_report("a_flat_3_radiator");
    let mut board = b.sim.world_mut().resource_mut::<GigBoard>();
    board.repair = Some(job);
    board.taken = Some(GigKind::Repair);
    b.break_and_report(RADIATOR);
    b.decide(RADIATOR, RepairBy::Myself).unwrap();
    assert!(b.may_enter("a_flat_3_living") && b.may_enter("c_flat_1_living"));
    b.equip();
    let ids = |b: &Buyer, key: &str| {
        let options = b.sim.player_options(object(key));
        let ids = options.into_iter().map(|o| o.interaction);
        ids.collect::<Vec<_>>()
    };
    assert_eq!(ids(&b, "a_flat_3_radiator"), ["gig.repair_radiator"]);
    stand_in(&mut b.sim, "a_flat_3_living");
    b.sim.step();
    b.choose_at("a_flat_3_radiator", REPAIR);
    assert!(!b.busy());
    stand_in(&mut b.sim, "c_flat_1_living");
    b.sim.step();
    assert_eq!(b.blocked(RADIATOR, REPAIR), Some(None));
    assert_eq!(
        b.sim.world().resource::<GigBoard>().taken,
        Some(GigKind::Repair)
    );
}

/// Der ganze Weg: Werkzeug und Ersatzteil im Kiosk kaufen, hingehen, reparieren. Das ist
/// billiger als der Handwerker, und das Werkzeug reicht für die nächste Reparatur.
#[test]
fn vom_kiosk_bis_zur_heizung() {
    let registry = registry();
    let mut b = landlord(&registry, PRICE.cents() - 1);
    b.until(SimTime::at(1, 12, 0));
    b.break_and_report(RADIATOR);
    b.decide(RADIATOR, RepairBy::Myself).unwrap();
    stand_in(&mut b.sim, "kiosk_shop");
    b.sim.step();
    for (key, interaction) in [
        ("kiosk_display_1", "goods.take_tools"),
        ("kiosk_display_1", "goods.take_spare_parts"),
        ("kiosk_counter_1", "checkout.pay"),
    ] {
        // Dort ist manchmal gerade jemand.
        while b.blocked(key, interaction) != Some(None) {
            b.sim.step();
            assert!(
                b.sim.now() < SimTime::at(1, 14, 0),
                "{:?}",
                b.blocked(key, interaction)
            );
        }
        b.choose_at(key, interaction);
        while b.busy() {
            b.sim.step();
        }
    }
    let carried = b.sim.player_carried();
    assert!(
        carried.len() == 2 && carried.iter().all(|c| !c.unpaid),
        "{carried:?}"
    );
    // 15 € und 8 €.
    assert_eq!(b.funds(), PRICE - Money(1) - Money(2_300));
    stand_in(&mut b.sim, "c_flat_1_living");
    b.sim.step();
    b.choose_at(RADIATOR, REPAIR);
    while b.busy() {
        b.sim.step();
    }
    assert_eq!((b.state(RADIATOR), b.goods()), (None, vec!["tools".into()]));
    b.conserved();
}
