//! Rechnungen des Handwerkers: Frist, Zahlen, Abbuchung und Bestellen auf Pump.

use super::super::tests::{Buyer, landlord};
use super::*;
use crate::craft::{JobOrigin, OrderRequest};
use crate::player::estate::repair::{RepairError, RepairState};
use crate::player::tests::registry;
use crate::population::object_id;
use city_core::{Intent, RepairBy};

const PRICE: Money = Money(7_900);
const DAY: u64 = SimTime::TICKS_PER_DAY;
/// Grundbedarf, der bei Abbuchungen bleibt.
const KEEP: Money = Money(15_000);
const RADIATORS: [&str; 4] = [
    "c_flat_1_radiator",
    "c_flat_2_radiator",
    "c_flat_1_stove",
    "c_flat_2_stove",
];

impl Buyer {
    fn order_repair(&mut self, key: &str) -> Result<(), RepairError> {
        self.sim.drain_player_events();
        let object = object_id("mini", key);
        let by = RepairBy::Craftsman;
        let intent = Intent::DecideRepair { object, by };
        self.sim.push_intent(self.sim.now(), intent).unwrap();
        self.sim.step();
        let answer = self
            .sim
            .drain_player_events()
            .into_iter()
            .find_map(|e| match e.kind {
                PlayerEventKind::RepairDecided { .. } => Some(Ok(())),
                PlayerEventKind::RepairRejected(error) => Some(Err(error)),
                _ => None,
            });
        answer.expect("eine Antwort")
    }

    /// Die Heizung ist repariert, die Rechnung eben gekommen.
    pub(crate) fn billed(&mut self) -> JobId {
        self.break_and_report(RADIATORS[0]);
        self.order_repair(RADIATORS[0]).unwrap();
        loop {
            if let Some((id, _)) = self.sim.player_bills().next() {
                return id;
            }
            self.until(self.sim.now() + 60);
            assert!(self.sim.now() < SimTime::at(6, 0, 0), "keine Rechnung");
        }
    }

    fn bill(&self) -> &Bill {
        self.sim.player_bills().next().expect("eine Rechnung").1
    }

    fn pay(&mut self, JobId(bill): JobId) -> (Money, Money) {
        self.sim.drain_player_events();
        let intent = Intent::PayBill { bill };
        self.sim.push_intent(self.sim.now(), intent).unwrap();
        self.sim.step();
        let events = self.sim.drain_player_events();
        let mut answers = events.iter().filter_map(|e| match e.kind {
            PlayerEventKind::BillPaid { paid, open } => Some((paid, open)),
            _ => None,
        });
        let answer = answers.next().expect("eine Antwort");
        assert_eq!(answers.next(), None);
        answer
    }

    fn spent(&self) -> Money {
        self.sim.ledger().outflow(FlowCategory::CraftServices)
    }

    fn overdue_letters(&self) -> usize {
        let all = self.sim.player_messages();
        all.filter(|m| matches!(m.kind, MessageKind::BillOverdue { .. }))
            .count()
    }
}

/// Bis 08:00 nach drei vollen Tagen.
#[test]
fn die_frist_laesst_drei_volle_tage() {
    for (now, expected) in [
        (SimTime::at(2, 8, 0), SimTime::at(5, 8, 0)),
        (SimTime::at(2, 8, 1), SimTime::at(6, 8, 0)),
        (SimTime::at(2, 7, 59), SimTime::at(5, 8, 0)),
    ] {
        assert_eq!(due(now, 3), expected);
    }
}

/// Er zahlt innerhalb der Frist, wann er will, auch in Teilen. Vorher bucht niemand etwas ab.
#[test]
fn zahlen_wann_er_will() {
    let mut b = landlord(&registry(), 0);
    let id = b.billed();
    let before = b.spent();
    b.set_funds(Money(5_000));
    let (due, issued) = (b.bill().due, b.bill().issued);
    assert!(due.ticks() - issued.ticks() >= 3 * DAY && due.tick_of_day() == PAYDAY_OFFSET_TICKS);
    b.until(issued + DAY);
    assert_eq!((b.spent(), b.bill().open), (before, PRICE));
    assert_eq!(b.pay(id), (Money(5_000), Money(2_900)));
    assert_eq!(b.funds(), Money::ZERO);
    assert_eq!(b.pay(id), (Money::ZERO, Money(2_900)));
    b.set_funds(Money(10_000));
    assert_eq!(b.pay(id), (Money(2_900), Money::ZERO));
    assert_eq!((b.funds(), b.spent() - before), (Money(7_100), PRICE));
    assert_eq!(b.pay(id), (Money::ZERO, Money::ZERO));
    b.until(due + DAY);
    assert_eq!((b.spent() - before, b.overdue_letters()), (PRICE, 0));
    b.conserved();
}

/// Nach der Frist wird abgebucht, was über dem Grundbedarf liegt, jeden Morgen. Auf den Rest kommt
/// einmal die Mahngebühr. Bis alles bezahlt ist, kommt kein Handwerker; selbst reparieren geht, und
/// von Hand zahlen auch. Alles zusammen kostet Preis und eine Gebühr, mehr nicht.
#[test]
fn nach_der_frist_wird_abgebucht() {
    let mut b = landlord(&registry(), 0);
    let id = b.billed();
    let (due, before) = (b.bill().due, b.spent());
    b.set_funds(KEEP + Money(5_000));
    b.until(due);
    assert_eq!((b.bill().open, b.overdue_letters()), (PRICE, 0));
    b.until(due + 1);
    // 29 € Rest und 5 % davon.
    let fee = Money(145);
    assert_eq!((b.funds(), b.bill().open), (KEEP, Money(2_900) + fee));
    assert_eq!((b.bill().fee, b.overdue_letters()), (fee, 1));
    let letter = b.sim.player_messages().next_back().unwrap();
    assert!(
        matches!(letter.kind, MessageKind::BillOverdue { open: Money(3_045), fee: of, .. } if of == fee)
    );

    b.break_and_report(RADIATORS[1]);
    assert_eq!(b.order_repair(RADIATORS[1]), Err(RepairError::Overdue));
    let object = object_id("mini", RADIATORS[1]);
    let by = RepairBy::Myself;
    let intent = Intent::DecideRepair { object, by };
    b.sim.push_intent(b.sim.now(), intent).unwrap();
    b.sim.step();
    let state = b.sim.player_house_defects()[0].state;
    assert!(matches!(state, RepairState::Myself { .. }));

    // Am nächsten Morgen kommt keine zweite Gebühr dazu.
    b.set_funds(KEEP + Money(1_000));
    b.until(due + DAY + 1);
    assert_eq!((b.funds(), b.bill().open), (KEEP, Money(2_045)));
    assert_eq!((b.bill().fee, b.overdue_letters()), (fee, 1));
    // Keine Sackgasse: Vom Grundbedarf zahlt er von Hand, und der Handwerker kommt wieder.
    let open = b.bill().open;
    assert_eq!(b.pay(id), (open, Money::ZERO));
    assert_eq!(b.spent() - before, PRICE + fee);
    assert_eq!(b.order_repair(RADIATORS[1]), Ok(()));
    b.conserved();
}

/// Die Gebühr zählt nur auf den Rest: Wer vorher einen Teil zahlt, zahlt weniger, und wer am Ende
/// der Frist genug über dem Grundbedarf hat, gar keine.
#[test]
fn mahngebuehr_nur_auf_den_rest() {
    for (paid, funds, fee) in [
        (Money::ZERO, Money::ZERO, Some(Money(395))),
        (Money(5_900), Money::ZERO, Some(Money(100))),
        (Money::ZERO, KEEP + PRICE, None),
        (Money::ZERO, KEEP + PRICE - Money(1), Some(Money::ZERO)),
    ] {
        let mut b = landlord(&registry(), 0);
        let id = b.billed();
        let due = b.bill().due;
        if paid.is_positive() {
            b.set_funds(paid);
            assert_eq!(b.pay(id).0, paid);
        }
        b.until(due);
        b.set_funds(funds);
        b.until(due + 1);
        let left = b.sim.player_bills().next().map(|(_, bill)| bill.fee);
        assert_eq!(left, fee, "{paid} gezahlt, {funds} auf dem Konto");
    }
}

/// Ohne das Geld ist höchstens eine Reparatur zugleich unbezahlt, ob bestellt oder schon berechnet.
/// Hat er das Geld für beide, geht auch die zweite.
#[test]
fn hoechstens_eine_auf_pump() {
    let mut b = landlord(&registry(), 0);
    for key in &RADIATORS[..3] {
        b.break_and_report(key);
    }
    // Gleich nach dem Kauf ist mehreres kaputt: Die erste geht ohne Geld, die zweite nicht.
    assert_eq!(b.order_repair(RADIATORS[0]), Ok(()));
    let too_many = Err(RepairError::TooManyUnpaid);
    assert_eq!(b.order_repair(RADIATORS[1]), too_many);
    while b.sim.player_bills().next().is_none() {
        b.until(b.sim.now() + 3_600);
    }
    assert_eq!(b.order_repair(RADIATORS[1]), too_many);
    // Ein Cent zu wenig für beide.
    b.set_funds(PRICE.times(2) - Money(1));
    assert_eq!(b.order_repair(RADIATORS[1]), too_many);
    b.set_funds(PRICE.times(2));
    assert_eq!(b.order_repair(RADIATORS[1]), Ok(()));
    // Oder er bezahlt die erste.
    let id = b.sim.player_bills().next().unwrap().0;
    assert_eq!(b.pay(id), (PRICE, Money::ZERO));
    assert_eq!(b.order_repair(RADIATORS[2]), too_many);
}

/// Der Autopilot bestellt nie auf Pump und rechnet offene Rechnungen mit. Er zahlt, sobald das
/// Geld für die ganze Rechnung da ist, nach der Frist mit allem, was er hat.
#[test]
fn autopilot_zahlt_sobald_es_reicht() {
    let autopilot = |b: &mut Buyer| {
        let now = b.sim.now();
        b.sim.push_intent(now, Intent::SetAutopilot(true)).unwrap();
        b.sim.step();
    };
    let mut b = landlord(&registry(), 0);
    b.billed();
    b.break_and_report(RADIATORS[1]);
    autopilot(&mut b);
    b.set_funds(PRICE - Money(1_000));
    b.until(b.sim.now() + 2 * SimTime::NEEDS_PERIOD);
    assert_eq!(b.bill().open, PRICE);
    // Ein paar Euro mehr, denn er kauft auch ein. Für den zweiten Auftrag reicht es danach nicht.
    b.set_funds(PRICE + Money(2_000));
    b.until(b.sim.now() + SimTime::NEEDS_PERIOD);
    assert_eq!(b.sim.player_bills().count(), 0);
    assert!(b.sim.craft_jobs().active.is_empty());

    let mut b = landlord(&registry(), 0);
    b.billed();
    let due = b.bill().due;
    b.until(SimTime(due.ticks() - 60));
    autopilot(&mut b);
    b.set_funds(Money(5_000));
    b.until(due + 1);
    assert_eq!((b.funds(), b.overdue_letters()), (Money::ZERO, 1));
    assert_eq!(b.bill().open, Money(2_900) + Money(145));
}

/// Mit dem Haus gehen seine Rechnungen nicht zurück, auch nicht im Hash, und das Angebot kann
/// trotzdem wiederkommen.
#[test]
fn rechnungen_bleiben_nach_der_rueckgabe() {
    let mut b = landlord(&registry(), 0);
    let id = b.billed();
    let now = b.sim.now();
    super::super::give_back(b.sim.world_mut(), now);
    assert!(b.sim.player_house().is_none());
    assert_eq!(b.bill().open, PRICE);
    let hash = b.sim.state_hash();
    b.sim.world_mut().resource_mut::<Estate>().bills.clear();
    assert_ne!(b.sim.state_hash(), hash);

    let mut b = landlord(&registry(), 0);
    assert_eq!(b.billed(), id);
    super::super::give_back(b.sim.world_mut(), now);
    b.set_funds(Money(200_000));
    b.until(now + 2 * SimTime::NEEDS_PERIOD);
    assert!(b.sim.house_offer().is_some());
    assert_eq!(b.pay(id).1, Money::ZERO);
}

/// Auch für seine Mietwohnung zahlt er auf Rechnung, ob mit oder ohne Haus.
#[test]
fn auftrag_fuer_die_mietwohnung() {
    let registry = registry();
    let mut b = super::super::tests::buyer(&registry, 20_000);
    let object = object_id("mini", "a_flat_2_faucet");
    assert!(b.sim.fail_object_for_test(object));
    let request = OrderRequest {
        object,
        payer: b.account(),
        origin: JobOrigin::Task(b.sim.player().unwrap()),
        defect: None,
    };
    let now = b.sim.now();
    crate::craft::place_order(b.sim.world_mut(), request, now).unwrap();
    while b.sim.player_bills().next().is_none() {
        b.until(b.sim.now() + 3_600);
        assert!(b.sim.now() < SimTime::at(6, 0, 0));
    }
    assert_eq!(b.bill().object, object);
}

/// Mitten in der Frist und mit überfälliger Rechnung, für die Tests der Speicherstände.
pub(crate) fn open_and_overdue(registry: &city_content::Registry) -> [SimWorld; 3] {
    let mut open = landlord(registry, 0);
    open.billed();
    let mut overdue = landlord(registry, 0);
    overdue.billed();
    let due = overdue.bill().due;
    overdue.until(SimTime(due.ticks() - 20 * SimTime::TICKS_PER_MINUTE));
    // Die Mahngebühr ist schon berechnet, der nächste Morgen darf keine zweite bringen.
    let mut charged = landlord(registry, 0);
    charged.billed();
    charged.until(due + SimTime::TICKS_PER_HOUR);
    assert!(charged.bill().fee.is_positive());
    [open.sim, overdue.sim, charged.sim]
}
