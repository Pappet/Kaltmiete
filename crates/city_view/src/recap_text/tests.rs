use super::*;
use crate::act_text::tests::assert_plain;
use crate::walk_tests::registry;
use city_core::{ContractId, ObjectId};
use city_sim::maintenance::DefectId;
use city_sim::player::{MessageKind, RecapPeriod};
use city_sim::rent::{Charge, DunningStage};

const MORNING: SimTime = SimTime::at(8, 7, 0);
const CONTRACT: ContractId = ContractId(1);

fn closed(
    income: &[(RecapKind, i64)],
    expenses: &[(RecapKind, i64)],
    ids: (u64, u64),
) -> ClosedPeriod {
    let sums = |all: &[(RecapKind, i64)]| all.iter().map(|&(k, c)| (k, Money(c))).collect();
    let period = RecapPeriod {
        since: SimTime::at(7, 7, 5),
        opening: Money(25_000),
        income: sums(income),
        expenses: sums(expenses),
        first_message: ids.0,
    };
    ClosedPeriod {
        until: MORNING,
        closing: period.opening + period.change(),
        period,
        end_message: ids.1,
    }
}

fn message(id: u64, hour: u64, kind: MessageKind) -> Message {
    Message {
        id,
        at: SimTime::at(7, hour, 0),
        kind,
        read: true,
    }
}

fn rent() -> PlayerRent {
    PlayerRent {
        next: Some(Charge {
            due: SimTime::at(14, 8, 0),
            cold: Money(10_650),
            utilities: Money(1_775),
            reduction: Money::ZERO,
        }),
        arrears: Money::ZERO,
        dunning: DunningStage::None,
        eviction_at: None,
    }
}

fn data<'a>(closed: &'a ClosedPeriod, messages: &'a [Message]) -> Data<'a> {
    Data {
        closed,
        messages: messages.iter().collect(),
        rent: Some(rent()),
        job: None,
        now: MORNING,
    }
}

fn texts(lines: &[Line]) -> Vec<&str> {
    lines.iter().map(|l| l.text.as_str()).collect()
}

fn defect(id: u32) -> MessageKind {
    MessageKind::Defect {
        defect: DefectId(id),
        object: ObjectId(id),
        type_id: "radiator".into(),
    }
}

/// Ein Tag mit Miete und Ereignissen, Wort für Wort.
#[test]
fn tag_mit_miete() {
    let closed = closed(
        &[(RecapKind::SocialBenefit, 12_000)],
        &[(RecapKind::Purchase, 1_250), (RecapKind::Rent, 12_425)],
        (3, 6),
    );
    let paid = MessageKind::Rent {
        contract: CONTRACT,
        charged: Money(12_425),
        paid: Money(12_425),
        arrears: Money::ZERO,
    };
    let amount = Money(12_000);
    let messages = [
        message(2, 6, defect(9)),
        message(3, 8, MessageKind::SocialBenefit { amount }),
        message(4, 8, paid),
        message(5, 20, defect(1)),
        message(6, 21, defect(2)),
    ];
    let page = page(&data(&closed, &messages), &registry());
    assert_eq!(page.span, "Tag 8, Mo 07:05 bis Tag 9, Di 07:00");
    assert_eq!(page.balance, "Kontostand um 07:00: 233,25 €");
    assert_eq!(page.change, "−16,75 € in dieser Zeit");
    assert_eq!(
        texts(&page.money),
        [
            "Sozialleistung                      +120,00 €",
            "Miete                               −124,25 €",
            "Einkäufe                             −12,50 €",
        ]
    );
    // Nur die Nachrichten 3 bis 5: 2 stand im vorigen, 6 kommt in den nächsten.
    assert_eq!(
        texts(&page.events),
        [
            "gestern 08:00 Sozialleistung 120,00 €",
            "gestern 08:00 Miete gezahlt 124,25 €",
            "gestern 20:00 Heizkörper ist kaputt",
        ]
    );
    assert_eq!(page.events[2].tone, Tone::Notice);
    assert_eq!(
        texts(&page.outlook),
        ["Nächste Miete 124,25 € · Mo 08:00, in 6 Tagen"]
    );
}

/// Ein Tag, an dem nichts war, sagt das.
#[test]
fn ruhiger_tag() {
    let closed = closed(&[], &[], (4, 4));
    let old = [message(3, 8, defect(1))];
    let page = page(&data(&closed, &old), &registry());
    assert_eq!(page.balance, "Kontostand um 07:00: 250,00 €");
    assert_eq!(page.change, "so viel wie beim letzten Mal");
    assert_eq!(texts(&page.money), ["Kein Geld bekommen, keins ausgegeben"]);
    assert_eq!(texts(&page.events), [NO_EVENTS]);
    assert_eq!(page.outlook.len(), 1);
}

/// Beim Nachlesen stehen beide Zeiten da: Zwischen Aufwachen und Lesen kam die Miete.
#[test]
fn nachlesen() {
    let closed = closed(&[], &[], (0, 0));
    let mut data = data(&closed, &[]);
    assert_eq!(page(&data, &registry()).outlook_title, "Was kommt");
    data.now = MORNING + (SimTime::TICKS_PER_MINUTE - 1);
    assert_eq!(page(&data, &registry()).outlook_title, "Was kommt");
    data.now = MORNING + SimTime::TICKS_PER_HOUR;
    let page = page(&data, &registry());
    assert_eq!(page.balance, "Kontostand um 07:00: 250,00 €");
    assert_eq!(page.outlook_title, "Was kommt, Stand Di 08:00");
}

/// Rückstand und Auszug stehen im Ausblick, nach der Räumung gibt es keinen Vertrag.
#[test]
fn ausblick() {
    let closed = closed(&[], &[], (0, 0));
    let mut data = data(&closed, &[]);
    let rent = data.rent.as_mut().unwrap();
    rent.arrears = Money(12_425);
    rent.dunning = DunningStage::Reminder;
    let lines = page(&data, &registry()).outlook;
    assert_eq!(lines[1].text, "Rückstand 124,25 € · gemahnt");
    assert_eq!(lines[1].tone, Tone::Notice);
    data.rent = None;
    let lines = page(&data, &registry()).outlook;
    assert_eq!(texts(&lines), ["Du hast keinen Mietvertrag"]);
}

/// Mit Stelle steht die nächste Schicht zuerst da, sonst nichts dazu. Die Seite bleibt
/// auch mit Rückstand, Minderung und Auszug hoch genug.
#[test]
fn naechste_schicht() {
    let closed = closed(&[], &[], (0, 0));
    let mut data = data(&closed, &[]);
    let first = |data: &Data| page(data, &registry()).outlook[0].text.clone();
    assert!(first(&data).starts_with("Nächste Miete"));
    let day = MORNING.day();
    for (start, want) in [
        (SimTime::at(day + 1, 7, 0), " 07:00, morgen"),
        (SimTime::at(day + 3, 7, 0), " 07:00, in 3 Tagen"),
        (SimTime::at(day, 7, 0), "Deine Schicht läuft bis 13:00"),
    ] {
        data.job = Some(JobView {
            start,
            end: start + 6 * SimTime::TICKS_PER_HOUR,
            warnings: 0,
            owed: Money::ZERO,
            worked: None,
        });
        let text = first(&data);
        assert!(text.ends_with(want), "{text}");
        assert!(text.chars().count() <= RECAP_CHARS, "{text}");
        assert_plain(&text);
    }
    let rent = data.rent.as_mut().unwrap();
    rent.arrears = Money(12_425);
    rent.eviction_at = Some(SimTime::at(day + 3, 8, 0));
    rent.next.as_mut().unwrap().reduction = Money(500);
    assert_eq!(page(&data, &registry()).outlook.len(), OUTLOOK_LINES);
}

/// Zu viele Nachrichten: Die dringenden bleiben in ihrer Reihenfolge stehen, der Rest ist
/// gezählt, auch was das Postfach schon verdrängt hat.
#[test]
fn viele_ereignisse() {
    let amount = Money(1);
    let mut messages: Vec<Message> = (0..8)
        .map(|id| message(id, id, MessageKind::SocialBenefit { amount }))
        .collect();
    messages[6].kind = defect(1);
    messages[7].kind = MessageKind::Termination {
        contract: CONTRACT,
        arrears: Money(1),
        eviction_at: SimTime::at(20, 8, 0),
    };
    let all = closed(&[], &[], (0, 8));
    let page_of = |closed: &ClosedPeriod, from: usize| {
        page(&data(closed, &messages[from..]), &registry()).events
    };
    let events = page_of(&all, 0);
    assert_eq!(events.len(), EVENT_LINES);
    assert!(events[0].text.starts_with("gestern 00:00"));
    assert!(events[3].text.ends_with("Heizkörper ist kaputt"));
    assert!(events[4].text.ends_with("Kündigung"));
    assert_eq!(events[5].text, "und 3 weitere Nachrichten");
    // Die ersten fünf gibt es im Postfach nicht mehr.
    let events = page_of(&all, 5);
    assert_eq!(events.len(), 4);
    assert_eq!(events[3].text, "und 5 weitere Nachrichten");
    let events = page_of(&closed(&[], &[], (4, 8)), 5);
    assert_eq!(events[3].text, "und eine weitere Nachricht");
}

/// Jede Art hat ihren eigenen Namen, keine Zeile ist zu lang, und was nicht hineinpasst,
/// ist zusammengezählt: Die Summe der Zeilen bleibt die Änderung.
#[test]
fn jede_art_und_ihre_breite() {
    use RecapKind::*;
    let kinds = [
        Wage,
        Pension,
        SocialBenefit,
        HousingBenefit,
        BottleDeposit,
        RentDeposit,
        Rent,
        RentArrears,
        Purchase,
        Repair,
        MovingAway,
        Other,
        Gig,
        StorageFee,
        HousePurchase,
        HouseRate,
        PropertyTax,
        Utilities,
    ];
    let mut names: Vec<&str> = kinds.into_iter().map(label).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), kinds.len());
    let cents = |line: &Line| -> i64 {
        let text = line.text.replace('−', "-");
        let digits = text.chars().filter(|c| c.is_ascii_digit() || *c == '-');
        digits.collect::<String>().parse().unwrap()
    };
    for n in 1..=kinds.len() {
        let sums = |by: i64| -> Vec<_> {
            let all = kinds[..n].iter().zip(1..);
            all.map(|(&k, i)| (k, 900_000 - by * i)).collect()
        };
        let closed = closed(&sums(1), &sums(7), (0, 0));
        let page = page(&data(&closed, &[]), &registry());
        assert_eq!(page.money.len(), (2 * n).min(MONEY_LINES));
        let total: i64 = page.money.iter().map(cents).sum();
        assert_eq!(Money(total), closed.period.change());
        let lines = page.money.iter().chain(&page.events).chain(&page.outlook);
        let single = [&page.span, &page.balance, &page.change, &page.outlook_title];
        for text in lines.map(|l| &l.text).chain(single) {
            assert!(text.chars().count() <= RECAP_CHARS, "{text}");
            assert_plain(text);
        }
    }
}
