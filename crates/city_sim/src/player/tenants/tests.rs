//! Die Kette von der Meldung bis zur leeren Wohnung in Haus C, das dem Spieler gehört.

use super::*;
use crate::economy::{AccountId, BookingPurpose, Party};
use crate::maintenance::Defects;
use crate::player::estate::tests::{Buyer, landlord};
use crate::player::tests::registry_with_new_house as registry;
use crate::population::object_id;
use crate::rent;
use crate::world::SimWorld;
use city_core::{Intent, Money, RepairBy};

const FLAT: &str = "mini/c_flat_1";
const FAUCET: &str = "c_flat_1_faucet";
const RADIATOR: &str = "c_flat_1_radiator";
const MINUTE: u64 = SimTime::TICKS_PER_MINUTE;
/// 144 € kalt und 24 € Nebenkosten je Woche, zwei Wochen Kaution.
const RENT: Money = Money(16_800);
const DEPOSIT: Money = Money(28_800);

fn contract(sim: &SimWorld) -> &Contract {
    let mut all = sim.contracts().active.values();
    all.find(|c| c.unit.0 == FLAT).expect("vermietet")
}

/// Die Post dieses Moduls, mit Zeit.
pub(crate) fn letters(sim: &SimWorld) -> Vec<(SimTime, MessageKind)> {
    let all = sim.player_messages().map(|m| (m.at, m.kind.clone()));
    all.filter(|(_, kind)| {
        matches!(
            kind,
            MessageKind::RentReduced { .. }
                | MessageKind::TenantUnhappy { .. }
                | MessageKind::TenantLeaves { .. }
                | MessageKind::TenantMovedOut { .. }
        )
    })
    .collect()
}

/// Vermieter seit Dienstag, und der Wasserhahn in C1 ist kaputt und gemeldet.
fn with_broken_faucet() -> Buyer {
    let mut b = landlord(&registry(), 50_000);
    b.break_and_report(FAUCET);
    b
}

impl Buyer {
    fn order(&mut self, object: &str, by: RepairBy) {
        let object = object_id("mini", object);
        let intent = Intent::DecideRepair { object, by };
        self.sim.push_intent(self.sim.now(), intent).unwrap();
        self.sim.step();
    }

    /// Läuft, bis die Post `found` enthält.
    fn until_letter(&mut self, found: fn(&MessageKind) -> bool) -> (SimTime, MessageKind) {
        loop {
            let letter = letters(&self.sim).into_iter().find(|(_, kind)| found(kind));
            if let Some(letter) = letter {
                return letter;
            }
            self.until(self.sim.now() + 5 * MINUTE);
            assert!(self.sim.now() < SimTime::at(40, 0, 0), "keine Post");
        }
    }
}

/// Vernachlässigt: weniger Miete, Warnung, Kündigung genau zum angekündigten Termin, Auszug. Je
/// Schritt ein Brief, und Miete und Kaution stimmen auf den Cent.
#[test]
fn vernachlaessigt_bis_zur_leeren_wohnung() {
    let mut b = with_broken_faucet();
    let id = contract(&b.sim).id;
    let defect = b.sim.world().resource::<Defects>().by_object[&object_id("mini", FAUCET)];
    b.sim.drain_bookings();
    b.until(SimTime::at(28, 12, 0));

    let got = letters(&b.sim);
    let [
        (reduced_at, reduced),
        (warned_at, warned),
        (left_at, leaves),
        (out_at, out),
    ] = &got[..]
    else {
        panic!("{got:#?}");
    };
    // Gemeldet am Dienstag, Tag 1: gemindert wird ab Donnerstag, vier Tage zu 20 %.
    assert_eq!(*reduced_at, SimTime::at(7, 8, 0));
    let unit = || FLAT.to_owned();
    let expected = MessageKind::RentReduced {
        contract: id,
        unit: unit(),
        defect,
        type_id: "kitchen_sink".into(),
        amount: Money(1_646),
    };
    assert_eq!(*reduced, expected);
    let MessageKind::TenantUnhappy { notice_at, .. } = *warned else {
        panic!("{warned:?}");
    };
    assert!(reduced_at < warned_at);
    assert_eq!(notice_at, *left_at);
    assert_eq!(left_at.day() - warned_at.day(), 6);
    let moves_out_at = SimTime::at(left_at.day() + 7, 8, 0);
    let expected = MessageKind::TenantLeaves {
        contract: id,
        unit: unit(),
        moves_out_at,
        cause: EndCause::TenantNotice,
    };
    assert_eq!(*leaves, expected);
    assert_eq!(*out_at, moves_out_at);
    let expected = MessageKind::TenantMovedOut {
        contract: id,
        unit: unit(),
        cause: EndCause::TenantNotice,
        from_deposit: Money::ZERO,
        refund: DEPOSIT,
        written_off: Money::ZERO,
    };
    assert_eq!(*out, expected);

    // Gezahlt ist genau die geminderte Miete, die Kaution ging ganz an den Mieter.
    let me = Party::Account(b.account());
    let (mut rents, mut refund) = (Vec::new(), Money::ZERO);
    for booking in b.sim.drain_bookings().iter().filter(|b| b.result.is_ok()) {
        match booking.purpose {
            BookingPurpose::Rent { contract, .. } if contract == id => {
                assert_eq!(booking.to, me);
                rents.push(booking.amount);
            }
            BookingPurpose::RentDepositRefund { contract } if contract == id => {
                refund += booking.amount;
            }
            BookingPurpose::RentDepositSettlement { contract } => assert_ne!(contract, id),
            _ => {}
        }
    }
    // Eine volle Woche zu 20 % sind 28,80 €.
    let full = RENT - Money(2_880);
    // Am Tag des Auszugs wird nichts mehr belastet.
    let paydays = (1..=4).filter(|week| SimTime::at(7 * week, 8, 0) < moves_out_at);
    assert_eq!(rents[0], RENT - Money(1_646));
    assert!(rents[1..].iter().all(|&rent| rent == full), "{rents:?}");
    assert_eq!(rents.len(), paydays.count());
    assert_eq!(refund, DEPOSIT);
    let flats = b.sim.player_flats();
    let flat = flats.iter().find(|f| f.unit == FLAT).unwrap();
    assert!(flat.contract.is_none());
    b.conserved();
}

/// Gepflegt: Der Handwerker kommt gleich, und es gibt keinen dieser Briefe.
#[test]
fn gepflegt_bleiben_die_mieter() {
    let mut b = with_broken_faucet();
    b.order(FAUCET, RepairBy::Craftsman);
    b.until(SimTime::at(28, 12, 0));
    assert_eq!(letters(&b.sim), []);
    assert_eq!(b.sim.player_tenants().len(), 2);
    assert_eq!(contract(&b.sim).arrears, Money::ZERO);
}

/// Die Warnung kommt früh genug: Wer gleich danach den Handwerker ruft, behält den Mieter, auch bei
/// der Heizung, die ihn am schnellsten vertreibt. Wartet er dort noch drei Tage, ist es zu spät.
#[test]
fn nach_der_warnung_ist_es_noch_zu_retten() {
    for (object, wait, stays) in [(FAUCET, 0, true), (RADIATOR, 0, true), (RADIATOR, 3, false)] {
        let mut b = landlord(&registry(), 50_000);
        b.break_and_report(object);
        let unhappy = |k: &MessageKind| matches!(k, MessageKind::TenantUnhappy { .. });
        let (at, _) = b.until_letter(unhappy);
        b.until(b.sim.now() + wait * SimTime::TICKS_PER_DAY);
        b.set_funds(Money(50_000));
        b.order(object, RepairBy::Craftsman);
        b.until(at + 10 * SimTime::TICKS_PER_DAY);
        assert!(b.sim.player_house_defects().is_empty());
        let leaves = contract(&b.sim).status.moves_out_at().is_some();
        println!("{object}, {wait} Tage: {:?}", letters(&b.sim));
        assert_eq!(leaves, !stays, "{object}, {wait} Tage gewartet");
    }
}

/// Ein Mieter im Rückstand: Auch Kündigung und Räumung kommen als Post, und die Kaution deckt, was
/// sie kann.
#[test]
fn raeumung_mit_rueckstand() {
    for (arrears, from_deposit, written_off) in [
        (Money(10_001), Money(10_001), Money::ZERO),
        (DEPOSIT + Money(1), DEPOSIT, Money(1)),
    ] {
        let mut b = landlord(&registry(), 10_000);
        let (id, tenant) = (contract(&b.sim).id, contract(&b.sim).tenant);
        let now = b.sim.now();
        let eviction_at = SimTime::at(now.day() + 7, 8, 0);
        let world = b.sim.world_mut();
        let mut contracts = world.resource_mut::<Contracts>();
        let owing = contracts.active.get_mut(&id).unwrap();
        (owing.arrears, owing.overdue_since) = (arrears, Some(now));
        rent::terminate(world, id, eviction_at, now);
        rent::move_out(world, tenant, EndCause::Eviction, now);
        assert_eq!(b.funds(), Money(10_000) + from_deposit);
        let kinds: Vec<_> = letters(&b.sim).into_iter().map(|(_, kind)| kind).collect();
        let expected = [
            MessageKind::TenantLeaves {
                contract: id,
                unit: FLAT.into(),
                moves_out_at: eviction_at,
                cause: EndCause::Eviction,
            },
            MessageKind::TenantMovedOut {
                contract: id,
                unit: FLAT.into(),
                cause: EndCause::Eviction,
                from_deposit,
                refund: DEPOSIT - from_deposit,
                written_off,
            },
        ];
        assert_eq!(kinds, expected);
        b.conserved();
        // Was er aus der Kaution bekam, kürzt seine Sozialleistung nicht (Notiz 0099).
        let income = crate::player::house_income::take(b.sim.world_mut());
        assert_eq!(income.map(|(_, kept)| kept), Some(Money::ZERO));
    }
}

/// Kauft er ein Haus, in dem schon jemand gekündigt hat, erfährt er es mit dem Kauf. Von anderen
/// Häusern hört er nichts.
#[test]
fn kauf_mit_gekuendigtem_mieter() {
    let registry = registry();
    let mut b = crate::player::estate::tests::buyer(&registry, 132_000);
    let id = contract(&b.sim).id;
    let now = b.sim.now();
    let moves_out_at = SimTime::at(8, 8, 0);
    rent::give_notice(b.sim.world_mut(), id, moves_out_at, 0, now);
    let other = b.sim.contracts().active.values();
    let other = other.filter(|c| c.landlord == AccountId::owner("mini", "landlord_a"));
    let other = other.map(|c| c.id).max().unwrap();
    rent::give_notice(b.sim.world_mut(), other, moves_out_at, 0, now);
    assert_eq!(letters(&b.sim), []);
    b.buy();
    let kinds: Vec<_> = letters(&b.sim).into_iter().map(|(_, kind)| kind).collect();
    let expected = MessageKind::TenantLeaves {
        contract: id,
        unit: FLAT.into(),
        moves_out_at,
        cause: EndCause::TenantNotice,
    };
    assert_eq!(kinds, [expected]);
}

/// Ein Stand kurz vor jedem Schritt der Kette, für die Tests der Speicherstände.
pub(crate) fn before_each_step() -> Vec<SimWorld> {
    let mut probe = with_broken_faucet();
    probe.until(SimTime::at(28, 12, 0));
    let steps: Vec<SimTime> = letters(&probe.sim).iter().map(|(at, _)| *at).collect();
    assert_eq!(steps.len(), 4);
    let mut stages = Vec::new();
    for at in steps {
        let mut b = with_broken_faucet();
        b.until(SimTime(at.ticks() - 20 * MINUTE));
        stages.push(b.sim);
    }
    stages
}
