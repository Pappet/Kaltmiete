use super::*;
use crate::act_text::tests::assert_plain;
use crate::hud::{CHAR_WIDTH, LABEL_SIZE};
use crate::walk_tests::registry;
use city_core::ContractId;
use city_core::PlaceId;
use city_sim::craft::JobId;
use city_sim::maintenance::DefectId;
use city_sim::player::RepairState;
use city_sim::rent::{Charge, EndCause};

/// Montag der zweiten Woche, 09:00.
const NOW: SimTime = SimTime::at(7, 9, 0);
const CONTRACT: ContractId = ContractId(1);
/// So viel bleibt ihm vor der Miete.
const KEEP: Money = Money(15_000);
/// Mehr hat kein Haushalt im Viertel.
const MUCH: Money = Money(999_999);

fn len(text: &str) -> usize {
    text.chars().count()
}

fn message(id: u64, at: SimTime, kind: MessageKind) -> Message {
    Message {
        id,
        at,
        kind,
        read: false,
    }
}

fn rent(charged: i64, paid: i64, arrears: i64) -> MessageKind {
    MessageKind::Rent {
        contract: CONTRACT,
        charged: Money(charged),
        paid: Money(paid),
        arrears: Money(arrears),
    }
}

fn broken(object: u32, type_id: &str) -> MessageKind {
    MessageKind::Defect {
        defect: DefectId(object),
        object: ObjectId(object),
        type_id: type_id.into(),
    }
}

fn repaired(object: u32, type_id: &str) -> MessageKind {
    MessageKind::Repair {
        defect: DefectId(object),
        object: ObjectId(object),
        type_id: type_id.into(),
    }
}

fn in_c1(registry: &Registry) -> PlaceId {
    registry.place_id("mini", "c_flat_1_living").unwrap()
}

fn house_defect(registry: &Registry, type_id: &str) -> MessageKind {
    MessageKind::HouseDefect {
        defect: DefectId(1),
        object: ObjectId(1),
        type_id: type_id.into(),
        place: in_c1(registry),
    }
}

fn house_repaired(registry: &Registry, type_id: &str) -> MessageKind {
    MessageKind::HouseRepaired {
        defect: DefectId(1),
        object: ObjectId(1),
        type_id: type_id.into(),
        place: in_c1(registry),
    }
}

fn bill_letter(registry: &Registry, type_id: &str, due: SimTime) -> MessageKind {
    MessageKind::RepairBill {
        job: JobId(4),
        type_id: type_id.into(),
        place: in_c1(registry),
        amount: Money(7_900),
        due,
    }
}

fn bakery() -> city_sim::economy::AccountId {
    city_sim::economy::AccountId::business("mini", "bakery")
}

fn defect(object: u32, since: SimTime) -> PlayerDefect {
    PlayerDefect {
        object: ObjectId(object),
        type_id: "radiator".into(),
        since,
        reported_at: None,
        deadline: None,
    }
}

/// Jede Art mit Titel und Einzelheiten.
#[test]
fn jede_art_im_klartext() {
    let registry = registry();
    let evict = |eviction_at| MessageKind::Termination {
        contract: CONTRACT,
        arrears: Money(24_850),
        eviction_at,
    };
    let reminder = MessageKind::Reminder {
        contract: CONTRACT,
        arrears: Money(12_425),
        next: Some(SimTime::at(14, 8, 0)),
    };
    let old = MessageKind::Reminder {
        contract: CONTRACT,
        arrears: Money(12_425),
        next: None,
    };
    let second = MessageKind::SecondReminder {
        contract: CONTRACT,
        arrears: Money(25_350),
        fee: Money(500),
        next: Some(SimTime::at(14, 8, 0)),
    };
    let eviction = MessageKind::Eviction {
        contract: CONTRACT,
        arrears: Money(24_850),
        refund: Money(0),
    };
    let benefit = MessageKind::SocialBenefit {
        amount: Money(15_000),
    };
    for (kind, name, detail, how) in [
        (
            benefit,
            "Sozialleistung 150,00 €",
            "Das Geld ist auf deinem Konto.",
            Tone::Bright,
        ),
        (
            MessageKind::BenefitCut {
                amount: Money(12_600),
                from_house: Money(2_400),
            },
            "Sozialleistung 126,00 €",
            "Letzte Woche blieben dir 24,00 €\nvon den Mieten. Das zählt als Einkommen.",
            Tone::Bright,
        ),
        (
            MessageKind::BenefitCut {
                amount: Money::ZERO,
                from_house: Money(16_800),
            },
            "Keine Sozialleistung",
            "Letzte Woche blieben dir 168,00 €\nvon den Mieten. Das zählt als Einkommen.",
            Tone::Bright,
        ),
        (
            rent(12_425, 12_425, 0),
            "Miete gezahlt 124,25 €",
            "Abgebucht.",
            Tone::Bright,
        ),
        (
            rent(12_425, 12_425, 5_000),
            "Miete gezahlt 124,25 €",
            "Abgebucht.\nRückstand 50,00 €.",
            Tone::Notice,
        ),
        (
            rent(12_425, 5_000, 7_425),
            "Miete nur teils gezahlt",
            "Fällig 124,25 €, gezahlt 50,00 €.\nRückstand 74,25 €.\n\
             Die ersten 150,00 € bleiben dir zum Leben.",
            Tone::Notice,
        ),
        (
            rent(12_425, 0, 12_425),
            "Miete nicht gezahlt",
            "Fällig 124,25 €, gezahlt 0,00 €.\nRückstand 124,25 €.\n\
             Die ersten 150,00 € bleiben dir zum Leben.",
            Tone::Notice,
        ),
        (
            MessageKind::Hired {
                business: bakery(),
                first: SimTime::at(8, 7, 0),
            },
            "Du hast die Stelle",
            "Erste Schicht: Di 07:00, morgen.\nLohn gibt es montags um 08:00.",
            Tone::Bright,
        ),
        (
            MessageKind::Wage {
                business: bakery(),
                amount: Money(26_500),
            },
            "Lohn 265,00 €",
            "Für deine Schichten seit dem letzten Montag.",
            Tone::Bright,
        ),
        (
            MessageKind::Warning {
                business: bakery(),
                count: 1,
                limit: 3,
            },
            "Verwarnung 1 von 3",
            "Du warst in deiner Schicht zu wenig da.\n\
             Bei 3 Verwarnungen verlierst du die Stelle.",
            Tone::Notice,
        ),
        (
            MessageKind::Dismissal {
                business: bakery(),
                rehire_at: SimTime::at(14, 0, 0),
            },
            "Du hast die Stelle verloren",
            "Du warst zu oft nicht da.\nNeu bewerben: frühestens Mo, in 7 Tagen.",
            Tone::Alarm,
        ),
        (
            MessageKind::Dismissal {
                business: bakery(),
                rehire_at: NOW,
            },
            "Du hast die Stelle verloren",
            "Du warst zu oft nicht da.\nDu kannst dich wieder bewerben.",
            Tone::Alarm,
        ),
        (
            MessageKind::GigCrates {
                shop: registry.place_id("mini", "kiosk_storage").unwrap(),
                count: 6,
                until: SimTime::at(7, 20, 0),
            },
            "Job: Kisten tragen",
            "6 Kisten fehlen noch im Lager: Kiosk.\nDie Palette steht vor der Tür.\n\
             Zeit hast du bis heute 20:00.",
            Tone::Bright,
        ),
        (
            MessageKind::GigRepair {
                place: registry.place_id("mini", "b_flat_5_living").unwrap(),
                type_id: "radiator".into(),
                until: SimTime::at(7, 20, 0),
            },
            "Job: Heizkörper reparieren",
            "Wohnung B5, Haus B, 3. OG.\nWerkzeug hast du dabei.\n\
             Zeit hast du bis heute 20:00.",
            Tone::Bright,
        ),
        // Ganz gemindert: nichts fällig, nichts offen.
        (
            rent(0, 0, 0),
            "Miete gezahlt 0,00 €",
            "Abgebucht.",
            Tone::Bright,
        ),
        (
            reminder,
            "Mahnung",
            "Du bist mit 124,25 € im Rückstand.\nZweite Mahnung: Mo 08:00.\n\
             Die ersten 150,00 € bleiben dir zum Leben.",
            Tone::Notice,
        ),
        // Aus einem Spielstand von früher.
        (
            old,
            "Mahnung",
            "Du bist mit 124,25 € im Rückstand.\n\
             Die ersten 150,00 € bleiben dir zum Leben.",
            Tone::Notice,
        ),
        (
            second,
            "Zweite Mahnung",
            "Rückstand 253,50 €.\nDarin 5,00 € Säumnisgebühr.\nKündigung: Mo 08:00.",
            Tone::Notice,
        ),
        (
            evict(SimTime::at(14, 8, 0)),
            "Kündigung",
            "Rückstand 248,50 €.\nAuszug Mo 08:00, in 7 Tagen.\n\
             Zahlst du vorher alles, bleibst du.",
            Tone::Alarm,
        ),
        (
            evict(SimTime::at(7, 8, 0)),
            "Kündigung",
            "Rückstand 248,50 €.\nAuszug war heute 08:00.",
            Tone::Alarm,
        ),
        (
            eviction,
            "Du hast die Wohnung verloren",
            "Rückstand 248,50 €.\nKaution zurück: 0,00 €.\n\
             Schlafen kannst du in der Notunterkunft.",
            Tone::Alarm,
        ),
        (
            MessageKind::Stored {
                count: 1,
                fee: Money(1_000),
            },
            "Deine Sachen lagern",
            "1 Stück aus deiner Wohnung lagert im\nGemeindezentrum. Abholen kostet 10,00 €.",
            Tone::Notice,
        ),
        (
            MessageKind::Stored {
                count: 7,
                fee: Money(1_000),
            },
            "Deine Sachen lagern",
            "7 Stück aus deiner Wohnung lagern im\nGemeindezentrum. Abholen kostet 10,00 €.",
            Tone::Notice,
        ),
        (
            MessageKind::MovedIn {
                contract: CONTRACT,
                deposit: Money(21_300),
                rent: Money(12_425),
            },
            "Du hast eine Wohnung",
            "Kaution 213,00 € und erste Woche 124,25 €\nsind gezahlt.",
            Tone::Bright,
        ),
        (
            MessageKind::HouseOffer {
                building: "mini/house_c".into(),
                price: Money(400_000),
                due_now: Money(132_000),
                weekly_rate: Money(10_000),
                weekly_rent: Money(33_600),
            },
            "Zu verkaufen: Haus C",
            "4000,00 €, sofort 1320,00 €,\ndann 100,00 € je Woche. Miete 336,00 €.\n\
             Stark abgenutzt. Kauf im Maklerbüro, Mo–Fr.",
            Tone::Bright,
        ),
        (
            MessageKind::HouseBought {
                building: "mini/house_c".into(),
                debt: Money(300_000),
                weekly_rate: Money(10_000),
                weekly_tax: Money(2_000),
            },
            "Haus C gehört dir",
            "Noch 3000,00 € in Raten zu 100,00 €,\ndazu 20,00 € Grundsteuer, montags.\n\
             Reparaturen zahlst jetzt du.",
            Tone::Bright,
        ),
        (
            MessageKind::HouseRateOpen {
                building: "mini/house_c".into(),
                open: Money(7_500),
                back_at: SimTime::at(21, 8, 0),
            },
            "Rate oder Steuer offen",
            "Offen sind 75,00 €.\nBleibt etwas offen, ist das Haus weg:\nMo 08:00, in 14 Tagen.",
            Tone::Notice,
        ),
        (
            MessageKind::HouseTaxOpen {
                building: "mini/house_c".into(),
                open: Money(4_000),
            },
            "Grundsteuer offen",
            "Offen sind 40,00 €. Abgebucht wird,\nsobald Geld da ist. Das Haus bleibt deins.",
            Tone::Notice,
        ),
        (
            MessageKind::HouseLost {
                building: "mini/house_c".into(),
            },
            "Haus C ist verloren",
            "Es war zu lange etwas offen. Es gehört\nwieder dem Verkäufer, du schuldest nichts.",
            Tone::Alarm,
        ),
        (
            MessageKind::HousePaidOff {
                building: "mini/house_c".into(),
            },
            "Haus C ist abbezahlt",
            "Ab jetzt zahlst du nur noch die Grundsteuer.\nVerlieren kannst du es nicht mehr.",
            Tone::Bright,
        ),
        (
            house_defect(&registry, "radiator"),
            "Haus: Heizkörper kaputt",
            "Wohnung C1, Haus C, EG.\nSolange es kaputt ist, steht es oben.\n\
             Dort entscheidest du, wer es repariert.",
            Tone::Notice,
        ),
        (
            house_repaired(&registry, "radiator"),
            "Haus: Heizkörper repariert",
            "Wohnung C1, Haus C, EG.\nEs funktioniert wieder.",
            Tone::Bright,
        ),
        (
            MessageKind::Applications {
                unit: "mini/c_flat_3".into(),
                count: 1,
            },
            "Bewerber: Wohnung C3",
            "Ein Haushalt hat sich gemeldet.\nMit M vergleichst du sie.",
            Tone::Bright,
        ),
        (
            MessageKind::Applications {
                unit: "mini/c_flat_3".into(),
                count: 3,
            },
            "Bewerber: Wohnung C3",
            "3 Haushalte haben sich gemeldet.\nMit M vergleichst du sie.",
            Tone::Bright,
        ),
        (
            MessageKind::TenantMovedIn {
                contract: CONTRACT,
                unit: "mini/c_flat_3".into(),
                tenant: "Nowak".into(),
                deposit: Money(28_800),
                rent: Money(16_800),
            },
            "Vermietet: Wohnung C3",
            "Eingezogen: Nowak.\nKaution 288,00 €, erste Woche 168,00 €.",
            Tone::Bright,
        ),
        (
            MessageKind::TenantCancelled {
                unit: "mini/c_flat_3".into(),
                tenant: "Nowak".into(),
            },
            "Der Einzug ist geplatzt",
            "Abgesagt: Nowak.\nDie Wohnung ist weiter inseriert.",
            Tone::Notice,
        ),
        (
            bill_letter(&registry, "radiator", SimTime::at(10, 8, 0)),
            "Rechnung: 79,00 €",
            "Repariert: Heizkörper, Wohnung C1.\nSie ist bezahlt.",
            Tone::Notice,
        ),
        (
            MessageKind::RentReduced {
                contract: CONTRACT,
                unit: "mini/c_flat_1".into(),
                defect: DefectId(1),
                type_id: "radiator".into(),
                amount: Money(5_760),
            },
            "Weniger Miete: Wohnung C1",
            "Diese Woche 57,60 € weniger.\nKaputt: Heizkörper.\nDas bleibt so, bis es repariert ist.",
            Tone::Notice,
        ),
        (
            MessageKind::TenantUnhappy {
                contract: CONTRACT,
                unit: "mini/c_flat_1".into(),
                notice_at: SimTime::at(13, 4, 30),
            },
            "Unzufrieden: Wohnung C1",
            "Dein Mieter denkt an Auszug.\nWird nichts besser, kündigt er\nSo 04:30, in 6 Tagen.",
            Tone::Notice,
        ),
        (
            MessageKind::TenantLeaves {
                contract: CONTRACT,
                unit: "mini/c_flat_1".into(),
                moves_out_at: SimTime::at(14, 8, 0),
                cause: EndCause::TenantNotice,
            },
            "Gekündigt: Wohnung C1",
            "Dein Mieter kündigt, weil Mängel bleiben.\nAuszug Mo 08:00, in 7 Tagen.\n\
             Eine Reparatur ändert das nicht mehr.",
            Tone::Notice,
        ),
        (
            MessageKind::TenantLeaves {
                contract: CONTRACT,
                unit: "mini/c_flat_1".into(),
                moves_out_at: SimTime::at(14, 8, 0),
                cause: EndCause::Eviction,
            },
            "Gekündigt: Wohnung C1",
            "Dein Mieter ist zu lange im Rückstand.\nAuszug Mo 08:00, in 7 Tagen.",
            Tone::Notice,
        ),
        (
            MessageKind::TenantMovedOut {
                contract: CONTRACT,
                unit: "mini/c_flat_1".into(),
                cause: EndCause::TenantNotice,
                from_deposit: Money(0),
                refund: Money(28_800),
                written_off: Money(0),
            },
            "Ausgezogen: Wohnung C1",
            "Die Wohnung ist leer.\nKaution 288,00 € zurück an den Mieter.",
            Tone::Notice,
        ),
        (
            MessageKind::TenantMovedOut {
                contract: CONTRACT,
                unit: "mini/c_flat_1".into(),
                cause: EndCause::Eviction,
                from_deposit: Money(28_800),
                refund: Money(0),
                written_off: Money(1_000),
            },
            "Ausgezogen: Wohnung C1",
            "Die Wohnung ist leer.\nKaution: dir 288,00 €, ihm 0,00 €.\nUnbezahlt bleiben 10,00 €.",
            Tone::Notice,
        ),
        (
            MessageKind::Reinstated { contract: CONTRACT },
            "Kündigung vom Tisch",
            "Alles ist bezahlt, du behältst die Wohnung.",
            Tone::Bright,
        ),
        (
            repaired(1, "radiator"),
            "Heizkörper ist repariert",
            "Es funktioniert wieder.",
            Tone::Bright,
        ),
        (
            broken(1, "mond"),
            "Etwas ist kaputt",
            "Inzwischen repariert.",
            Tone::Notice,
        ),
    ] {
        assert_eq!((title(&kind, &registry).as_str(), tone(&kind)), (name, how));
        let message = message(0, SimTime::at(7, 8, 0), kind);
        assert_eq!(
            message_detail(&message, NOW, Some(&[]), KEEP, &registry),
            detail
        );
        // Ohne Grundbedarf in der Balance fehlt der Satz.
        let bare = message_detail(&message, NOW, Some(&[]), Money::ZERO, &registry);
        assert_eq!(
            bare,
            detail.replace("\nDie ersten 150,00 € bleiben dir zum Leben.", "")
        );
    }
    let content = registry.balance.rent.keep_per_member;
    assert_eq!(content, KEEP);
}

/// Die Einzelheiten zu einem Defekt folgen dem Mangel, auch wenn dasselbe Objekt später
/// wieder ausfällt oder der Spieler die Wohnung verloren hat.
#[test]
fn defekt_je_nach_stand() {
    let at = SimTime::at(2, 6, 0);
    let registry = registry();
    let news = message(0, at, broken(1, "radiator"));
    let say = |open: Option<&[PlayerDefect]>| message_detail(&news, NOW, open, KEEP, &registry);
    let mut mine = defect(1, at);
    assert_eq!(say(Some(&[mine.clone()])), "Melden kannst du es oben.");
    // Schon beim Einzug kaputt: Die Nachricht ist jünger als der Ausfall.
    let before = defect(1, SimTime::ZERO);
    assert_eq!(say(Some(&[before])), "Melden kannst du es oben.");
    mine.reported_at = Some(at + 1);
    assert_eq!(say(Some(&[mine])), "Schon gemeldet.");
    for open in [vec![], vec![defect(2, at)], vec![defect(1, at + 1)]] {
        assert_eq!(say(Some(&open)), "Inzwischen repariert.", "{open:?}");
    }
    assert_eq!(say(None), "Das war in deiner alten Wohnung.");

    let mut open = defect(1, at);
    let say = |d: &PlayerDefect, now| defect_detail(d, false, now);
    assert_eq!(say(&open, at), "Kaputt seit heute 06:00, nicht gemeldet.");
    let late = SimTime::at(12, 6, 0);
    assert_eq!(say(&open, late), "Kaputt seit 10 Tagen, nicht gemeldet.");
    open.reported_at = Some(at);
    assert_eq!(
        say(&open, NOW),
        "Kaputt seit Mi 06:00, gemeldet.\nEinen Termin gibt es nicht."
    );
    open.deadline = Some(SimTime::at(8, 9, 0));
    assert_eq!(
        say(&open, NOW),
        "Kaputt seit Mi 06:00, gemeldet.\nDie Reparatur wird bis Di 09:00 beauftragt."
    );
    // Der Auftrag zählt, nicht die Frist.
    let due = SimTime::at(8, 9, 0);
    for (ordered, now, want) in [
        (false, due, "Die Reparatur wird bis Di 09:00 beauftragt."),
        (false, due + 1, "Noch ist niemand beauftragt."),
        (true, NOW, "Die Reparatur ist beauftragt."),
        (true, due + 1, "Die Reparatur ist beauftragt."),
    ] {
        let want = format!("Kaputt seit Mi 06:00, gemeldet.\n{want}");
        assert_eq!(defect_detail(&open, ordered, now), want);
    }
}

#[test]
fn zeitpunkte() {
    for (day, want, from) in [
        (7, "heute 08:00", "heute 08:00"),
        (6, "gestern 08:00", "gestern 08:00"),
        (5, "Sa 08:00", "Sa 08:00"),
        (1, "Di 08:00", "Di 08:00"),
        (0, "vor 7 Tagen", "7 Tagen"),
    ] {
        let at = SimTime::at(day, 8, 0);
        assert_eq!(
            (when(at, NOW).as_str(), since(at, NOW).as_str()),
            (want, from)
        );
    }
    // Kalendertage, nicht 24 Stunden.
    let night = SimTime::at(6, 23, 59);
    assert_eq!(when(night, SimTime::at(7, 0, 0)), "gestern 23:59");
    for (at, want) in [
        (SimTime::at(7, 10, 0), "heute"),
        (SimTime::at(8, 0, 0), "morgen"),
        (SimTime::at(14, 8, 0), "in 7 Tagen"),
    ] {
        assert_eq!(due_in(at, NOW), want);
    }
}

fn contract(reduction: i64, arrears: i64, dunning: DunningStage) -> PlayerRent {
    PlayerRent {
        next: Some(Charge {
            due: SimTime::at(14, 8, 0),
            cold: Money(10_650),
            reduction: Money(reduction),
            utilities: Money(1_775),
        }),
        arrears: Money(arrears),
        dunning,
        eviction_at: None,
    }
}

#[test]
fn miete_und_rueckstand() {
    let say = |rent: Option<&PlayerRent>| {
        let lines = rent_lines(rent, NOW);
        assert!(!lines.is_empty() && lines.len() <= RENT_LINES);
        for l in &lines {
            assert_plain(&l.text);
            assert!(len(&l.text) <= POST_CHARS, "{}", l.text);
        }
        lines
    };
    let texts = |rent: Option<&PlayerRent>| {
        let lines = say(rent).into_iter().map(|l| l.text);
        lines.collect::<Vec<_>>()
    };
    assert_eq!(texts(None), ["Du hast keinen Mietvertrag"]);
    let plain = "Nächste Miete 124,25 € · Mo 08:00, in 7 Tagen";
    assert_eq!(texts(Some(&contract(0, 0, DunningStage::None))), [plain]);
    assert_eq!(
        texts(Some(&contract(4_260, 0, DunningStage::None))),
        [
            "Nächste Miete 81,65 € · Mo 08:00, in 7 Tagen",
            "nach 42,60 € Mietminderung, voraussichtlich"
        ]
    );
    for (stage, want) in [
        (DunningStage::None, "Rückstand 124,25 €"),
        (DunningStage::Reminder, "Rückstand 124,25 € · gemahnt"),
        (
            DunningStage::SecondReminder,
            "Rückstand 124,25 € · zweimal gemahnt",
        ),
        (DunningStage::Terminated, "Rückstand 124,25 € · gekündigt"),
    ] {
        let lines = say(Some(&contract(0, 12_425, stage)));
        assert_eq!(
            (lines[1].text.as_str(), lines[1].tone),
            (want, Tone::Notice)
        );
    }
    // Räumung vor und nach der nächsten Fälligkeit, mit allen Zeilen zugleich.
    let mut last = contract(4_260, MUCH.0, DunningStage::Terminated);
    last.eviction_at = Some(SimTime::at(21, 8, 0));
    let lines = say(Some(&last));
    assert_eq!(lines.len(), RENT_LINES);
    assert_eq!(lines[3], line("Auszug Mo 08:00, in 14 Tagen", Tone::Alarm));
    (last.next, last.eviction_at) = (None, Some(SimTime::at(14, 8, 0)));
    let lines = texts(Some(&last));
    assert_eq!(lines[0], "Keine Miete mehr vor dem Auszug");
    assert_eq!(lines[2], "Auszug Mo 08:00, in 7 Tagen");
    // Alle Beträge bis unter tausend Euro je Woche passen.
    let mut dear = contract(9_999, 0, DunningStage::None);
    dear.next.as_mut().unwrap().cold = Money(99_999 + 9_999 - 1_775);
    assert!(texts(Some(&dear))[0].contains("999,99 €"));
}

/// Jede Art mit jedem Möbel, das in einer Wohnung stehen kann, und hohen Beträgen passt in
/// ihren Platz, ohne Reste aus der Programmierung.
#[test]
fn nachrichten_passen_in_ihren_platz() {
    let registry = registry();
    let (_, furn) = city_graybox::furnish_registry(&registry, "mini").unwrap();
    let homes = furn.boxes.iter().filter(|b| b.object.contains("_flat_"));
    let types: std::collections::BTreeSet<_> = homes.map(|b| &b.object_type).collect();
    assert!(types.len() > 5, "{types:?}");
    let much = MUCH.0;
    let mut kinds = vec![
        MessageKind::SocialBenefit { amount: MUCH },
        MessageKind::BenefitCut {
            amount: MUCH,
            from_house: MUCH,
        },
        rent(much, much, much),
        rent(much, 1, much),
        rent(much, 0, much),
        MessageKind::Reminder {
            contract: CONTRACT,
            arrears: MUCH,
            next: Some(SimTime::at(14, 8, 0)),
        },
        MessageKind::SecondReminder {
            contract: CONTRACT,
            arrears: MUCH,
            fee: MUCH,
            next: Some(SimTime::at(14, 8, 0)),
        },
        MessageKind::Stored {
            count: 9_999,
            fee: MUCH,
        },
        MessageKind::MovedIn {
            contract: CONTRACT,
            deposit: MUCH,
            rent: MUCH,
        },
        MessageKind::Reinstated { contract: CONTRACT },
        MessageKind::HouseOffer {
            building: "mini/house_c".into(),
            price: MUCH,
            due_now: MUCH,
            weekly_rate: MUCH,
            weekly_rent: MUCH,
        },
        MessageKind::HouseBought {
            building: "mini/house_c".into(),
            debt: MUCH,
            weekly_rate: MUCH,
            weekly_tax: MUCH,
        },
        MessageKind::HouseRateOpen {
            building: "mini/house_c".into(),
            open: MUCH,
            back_at: SimTime::at(14, 8, 0),
        },
        MessageKind::HouseTaxOpen {
            building: "mini/house_c".into(),
            open: MUCH,
        },
        MessageKind::HouseLost {
            building: "mini/house_c".into(),
        },
        MessageKind::HousePaidOff {
            building: "mini/house_c".into(),
        },
        MessageKind::Applications {
            unit: "mini/c_flat_3".into(),
            count: 99,
        },
        MessageKind::TenantMovedIn {
            contract: CONTRACT,
            unit: "mini/c_flat_3".into(),
            tenant: "Zimmermann".into(),
            deposit: MUCH,
            rent: MUCH,
        },
        MessageKind::TenantCancelled {
            unit: "mini/c_flat_3".into(),
            tenant: "Zimmermann".into(),
        },
        MessageKind::Eviction {
            contract: CONTRACT,
            arrears: MUCH,
            refund: MUCH,
        },
        MessageKind::TenantMovedOut {
            contract: CONTRACT,
            unit: "mini/c_flat_1".into(),
            cause: EndCause::Eviction,
            from_deposit: MUCH,
            refund: MUCH,
            written_off: MUCH,
        },
    ];
    for days in [0, 6, 7, 8, 21] {
        for cause in [EndCause::Eviction, EndCause::TenantNotice] {
            kinds.push(MessageKind::TenantLeaves {
                contract: CONTRACT,
                unit: "mini/c_flat_1".into(),
                moves_out_at: SimTime::at(days, 8, 0),
                cause,
            });
        }
        kinds.push(MessageKind::TenantUnhappy {
            contract: CONTRACT,
            unit: "mini/c_flat_1".into(),
            notice_at: SimTime::at(days, 4, 30),
        });
        kinds.push(MessageKind::Termination {
            contract: CONTRACT,
            arrears: MUCH,
            eviction_at: SimTime::at(days, 8, 0),
        });
    }
    for id in types {
        kinds.extend([broken(1, id), repaired(1, id)]);
        kinds.extend([house_defect(&registry, id), house_repaired(&registry, id)]);
        kinds.push(MessageKind::RentReduced {
            contract: CONTRACT,
            unit: "mini/c_flat_1".into(),
            defect: DefectId(1),
            type_id: id.clone(),
            amount: MUCH,
        });
    }
    // Ein Job in jeder Wohnung und im Kiosk, für alles, was er dort reparieren kann.
    let until = SimTime::at(8, 20, 0);
    let shop = registry.place_id("mini", "kiosk_storage").unwrap();
    kinds.push(MessageKind::GigCrates {
        shop,
        count: 20,
        until,
    });
    for b in &furn.boxes {
        let offered = &registry.objects[&b.object_type].interactions;
        if offered.iter().any(|i| i.starts_with("gig.repair")) {
            kinds.push(MessageKind::GigRepair {
                place: b.place,
                type_id: b.object_type.clone(),
                until,
            });
        }
    }
    let check = |text: &str| {
        assert_plain(text);
        assert!(text.lines().count() <= DETAIL_LINES, "{text}");
        assert!(text.lines().all(|l| len(l) <= POST_CHARS), "{text}");
    };
    for kind in kinds {
        let name = title(&kind, &registry);
        assert_plain(&name);
        assert!(len(&name) <= TITLE_CHARS, "{name}: {}", len(&name));
        for at in [6, 7] {
            let message = message(0, SimTime::at(at, 8, 0), kind.clone());
            for open in [None, Some(&[] as &[_]), Some(&[defect(1, SimTime::ZERO)])] {
                check(&message_detail(&message, NOW, open, MUCH, &registry));
            }
        }
    }
    for since in [0, 6, 7] {
        let mut d = defect(1, SimTime::at(since, 8, 0));
        check(&defect_detail(&d, false, NOW));
        d.reported_at = Some(d.since);
        for deadline in [None, Some(SimTime::ZERO), Some(SimTime::at(8, 9, 0))] {
            d.deadline = deadline;
            for ordered in [false, true] {
                check(&defect_detail(&d, ordered, NOW));
            }
        }
    }
}

#[test]
fn ausschnitt_folgt_der_wahl() {
    for len in 0..12 {
        for max in 1..8 {
            for cursor in 0..len.max(1) {
                let shown = window(len, cursor, max);
                assert_eq!(shown.len(), len.min(max));
                assert!(shown.end <= len);
                assert!(len == 0 || shown.contains(&cursor));
            }
        }
    }
    assert_eq!(window(50, 9, 6), 6..12);
}

/// Kasten mit so vielen Mängeln und Nachrichten, die Wahl überall einmal: Die Zeilenzahl
/// bleibt beim Blättern gleich, die Wahl ist immer zu sehen, und genau eine Zeile trägt sie.
#[test]
fn kasten_mit_viel_und_wenig() {
    let registry = registry();
    for messages in [0, 1, 6, 7, 50_u64] {
        for defects in [0, 1, 3, 5_u32] {
            let all: Vec<_> = (0..messages)
                .map(|id| message(id, SimTime::at(id / 8, 8, 0), rent(12_425, 0, 12_425)))
                .collect();
            let mut mail = Mail {
                now: NOW,
                rent: Some(contract(0, 0, DunningStage::None)),
                defects: Some((1..=defects).map(|i| defect(i, NOW)).collect()),
                ordered: BTreeSet::new(),
                house: Vec::new(),
                bills: BTreeMap::new(),
                messages: all.iter().rev().map(|m| (m, m.id > 2)).collect(),
                pick: None,
            };
            let rows = |page: &Page| {
                let lines = page.defects.iter().chain(&page.messages);
                lines.map(|l| l.text.clone()).collect::<Vec<_>>()
            };
            let entries = mail.entries();
            assert_eq!(entries.len() as u64, u64::from(defects) + messages);
            let empty = page(&mail, &registry);
            assert_eq!(empty.detail, "");
            for pick in entries {
                mail.pick = Some(pick);
                let page = page(&mail, &registry);
                let now = rows(&page);
                assert_eq!(now.len(), rows(&empty).len());
                assert!(page.defects.len() <= 1 + DEFECT_LINES);
                assert!(page.messages.len() <= 1 + MESSAGE_LINES);
                assert!(now.iter().all(|l| len(l) <= POST_CHARS), "{now:?}");
                let marked = now.iter().filter(|l| l.starts_with('>')).count();
                assert_eq!(marked, 1, "{pick:?} in {now:?}");
                assert_ne!(page.detail, "");
                assert!(len(page.keys) <= POST_CHARS);
            }
            let counts = |l: &Line, n: u64| l.text.contains(&format!(" von {n}"));
            assert_eq!(counts(&empty.messages[0], messages), messages > 6);
            let n = u64::from(defects);
            assert_eq!(counts(&empty.defects[0], n), defects > 3);
        }
    }
}

/// Wortlaut und Farben des Kastens, wie im Entwurf.
#[test]
fn kasten_im_wortlaut() {
    let registry = registry();
    let old = message(3, SimTime::at(2, 10, 20), repaired(2, "faucet"));
    let news = message(4, SimTime::at(6, 8, 0), rent(12_425, 0, 12_425));
    let mut mail = Mail {
        now: NOW,
        rent: Some(contract(0, 12_425, DunningStage::Reminder)),
        defects: Some(vec![defect(1, SimTime::at(7, 0, 0))]),
        ordered: BTreeSet::new(),
        house: Vec::new(),
        bills: BTreeMap::new(),
        messages: vec![(&news, true), (&old, false)],
        pick: Some(Pick::Defect(ObjectId(1))),
    };
    let now = page(&mail, &registry);
    assert_eq!(
        now.defects,
        [
            line("Kaputt in deiner Wohnung", Tone::Plain),
            line("> Heizkörper · nicht gemeldet", Tone::Notice),
        ]
    );
    assert_eq!(
        now.messages,
        [
            line("Nachrichten", Tone::Plain),
            line(" • gestern 08:00 Miete nicht gezahlt", Tone::Notice),
            line("   Mi 10:20      Wasserhahn ist repariert", Tone::Dim),
        ]
    );
    assert_eq!(now.detail, "Kaputt seit heute 00:00, nicht gemeldet.");
    assert_eq!(now.keys, "↑↓ wählen · Eingabe meldet · P schließt");
    assert_eq!(mail.reportable(), Some(ObjectId(1)));
    // Gemeldet: nichts mehr zu tun.
    mail.defects.as_mut().unwrap()[0].reported_at = Some(NOW);
    let now = page(&mail, &registry);
    assert_eq!(now.defects[1], line("> Heizkörper · gemeldet", Tone::Plain));
    assert_eq!(now.keys, "↑↓ wählen · P schließt");
    assert_eq!(mail.reportable(), None);
    mail.pick = Some(Pick::Message(3));
    let now = page(&mail, &registry);
    let picked = line(">  Mi 10:20      Wasserhahn ist repariert", Tone::Plain);
    assert_eq!(now.messages[2], picked);
    // Leer, und nach der Räumung ohne Mängel.
    (mail.messages, mail.pick) = (Vec::new(), None);
    (mail.defects, mail.rent) = (Some(Vec::new()), None);
    let now = page(&mail, &registry);
    assert_eq!(now.defects[0].text, "In deiner Wohnung ist nichts kaputt");
    assert_eq!(now.messages[0].text, "Noch keine Nachrichten");
    assert_eq!(now.keys, "P schließt");
    mail.defects = None;
    assert_eq!(page(&mail, &registry).defects, []);
}

#[test]
fn zaehler_und_einblendung() {
    let registry = registry();
    assert_eq!(unread_line(0, true), "");
    assert_eq!(unread_line(1, true), "1 neue Nachricht · P");
    assert_eq!(unread_line(50, false), "50 neue Nachrichten");
    let at = SimTime::at(7, 8, 0);
    let benefit = MessageKind::SocialBenefit {
        amount: Money(15_000),
    };
    let last = MessageKind::Termination {
        contract: CONTRACT,
        arrears: MUCH,
        eviction_at: NOW,
    };
    let all = [
        message(0, at, benefit),
        message(1, at, rent(12_425, 0, 12_425)),
        message(2, at, last),
    ];
    let say = |n: usize| {
        let picked: Vec<_> = all.iter().take(n).collect();
        toast(&picked, &registry)
    };
    assert_eq!(say(0), None);
    let one = say(1).unwrap();
    assert_eq!(one.heading, "Neue Nachricht");
    assert_eq!(one.titles, [line("Sozialleistung 150,00 €", Tone::Bright)]);
    // Das Dringende zuerst, höchstens zwei.
    let two = say(2).unwrap();
    assert_eq!(two.heading, "2 neue Nachrichten");
    let unpaid = line("Miete nicht gezahlt", Tone::Notice);
    assert_eq!(two.titles[0], unpaid);
    assert_eq!(two.titles[1], one.titles[0]);
    let three = say(3).unwrap();
    assert_eq!(three.heading, "3 neue Nachrichten");
    assert_eq!(three.titles, [line("Kündigung", Tone::Alarm), unpaid]);
    // Die Einblendung bleibt so schmal wie der Kompass.
    let width = |chars: usize| chars as f32 * CHAR_WIDTH * LABEL_SIZE + 16.0;
    assert!(width(TITLE_CHARS) <= crate::compass::WIDTH);
    assert!(width(len(TOAST_KEY)) <= crate::compass::WIDTH);
}

/// Mängel in seinem Haus stehen unter denen seiner Wohnung, mit dem, was er wählen kann. Jede
/// Zeile passt, für jedes Möbel und jeden Stand.
#[test]
fn maengel_in_seinem_haus() {
    let registry = registry();
    let price = Some(Money(7_900));
    let start = SimTime::at(8, 9, 0);
    let states = [
        (
            RepairState::Open { price },
            "offen",
            "Kaputt seit gestern 08:00.\nDer Handwerker kostet 79,00 €.",
            "Eingabe: Handwerker · J: selbst · P schließt",
        ),
        (
            RepairState::Open { price: None },
            "offen",
            "Kaputt seit gestern 08:00.\nEinen Handwerker gibt es nicht.",
            "J: selbst machen · P schließt",
        ),
        (
            RepairState::Myself { price },
            "machst du",
            "Werkzeug und Ersatzteile gibt es im Kiosk.\nDie Wohnung ist für dich offen.",
            "Eingabe: Handwerker · P schließt",
        ),
        (
            RepairState::Ordered {
                start,
                fixed: false,
            },
            "beauftragt",
            "Der Handwerker kommt etwa Di 09:00.",
            "J: selbst machen · P schließt",
        ),
        (
            RepairState::Ordered {
                start: SimTime(0),
                fixed: true,
            },
            "beauftragt",
            "Der Handwerker kommt bald.",
            "P schließt",
        ),
    ];
    for (state, word, detail, keys) in states {
        let house = |type_id: &str| HouseDefect {
            object: ObjectId(7),
            type_id: type_id.into(),
            place: in_c1(&registry),
            since: SimTime::at(6, 8, 0),
            state,
        };
        let mut mail = Mail {
            now: NOW,
            rent: None,
            defects: Some(Vec::new()),
            ordered: BTreeSet::new(),
            house: vec![house("radiator")],
            bills: BTreeMap::new(),
            messages: Vec::new(),
            pick: Some(Pick::House(ObjectId(7))),
        };
        let now = page(&mail, &registry);
        assert_eq!(now.defects[0].text, "Kaputt in deinem Haus");
        let row = format!("> Heizkörper, Wohnung C1 · {word}");
        assert_eq!(now.defects[1].text, row);
        let want = format!("Wohnung C1, Haus C, EG.\n{detail}");
        assert_eq!((now.detail.as_str(), now.keys), (want.as_str(), keys));
        assert!(now.detail.lines().count() <= DETAIL_LINES);
        assert!(
            now.detail
                .lines()
                .chain([now.keys])
                .all(|l| l.chars().count() <= POST_CHARS)
        );
        // Der längste Name einer Wohnung, für alles, was kaputtgehen kann.
        let empty = registry.place_id("mini", "c_flat_3_living").unwrap();
        for (type_id, object) in &registry.objects {
            if !object.interactions.iter().any(|i| i.starts_with("repair.")) {
                continue;
            }
            mail.house = vec![HouseDefect {
                place: empty,
                ..house(type_id)
            }];
            mail.pick = None;
            let alone = page(
                &Mail {
                    defects: None,
                    ..mail.clone()
                },
                &registry,
            )
            .defects;
            assert!(
                alone.iter().all(|l| l.text.chars().count() <= POST_CHARS),
                "{alone:?}"
            );
            mail.defects = Some((1..=3).map(|i| defect(i, NOW)).collect());
            let lines = page(&mail, &registry).defects;
            assert_eq!(lines.len(), 1 + DEFECT_LINES);
            assert!(
                lines.iter().all(|l| l.text.chars().count() <= POST_CHARS),
                "{lines:?}"
            );
        }
    }
}

/// Eine offene Rechnung nennt Betrag und Frist, und Eingabe zahlt sie. Ist die Frist um, steht
/// da, was das heißt. Jede Zeile passt.
#[test]
fn offene_rechnung() {
    let registry = registry();
    let overdue = |registry: &Registry, type_id: &str, fee| MessageKind::BillOverdue {
        job: JobId(4),
        type_id: type_id.into(),
        place: in_c1(registry),
        open: Money(2_900),
        fee,
    };
    let first = "Repariert: Heizkörper, Wohnung C1.";
    for (kind, title_is, open, detail) in [
        (
            bill_letter(&registry, "radiator", SimTime::at(10, 8, 0)),
            "Rechnung: 79,00 €",
            Money(7_900),
            "Offen 79,00 €, Frist Do 08:00, in 3 Tagen.\nDanach Abbuchung, auf den Rest 5 % Gebühr.",
        ),
        (
            bill_letter(&registry, "radiator", SimTime::at(7, 8, 0)),
            "Rechnung: 79,00 €",
            Money(2_900),
            "Offen 29,00 €, die Frist ist um.\nSolange kommt kein Handwerker.",
        ),
        (
            overdue(&registry, "radiator", Money(138)),
            "Rechnung überfällig",
            Money(2_900),
            "Offen 29,00 €, mit 1,38 € Mahngebühr.\nSolange kommt kein Handwerker.",
        ),
    ] {
        assert_eq!(title(&kind, &registry), title_is);
        let letter = message(0, NOW, kind);
        let mut mail = Mail {
            now: NOW,
            rent: None,
            defects: Some(Vec::new()),
            ordered: BTreeSet::new(),
            house: Vec::new(),
            bills: BTreeMap::from([(JobId(4), open)]),
            messages: vec![(&letter, true)],
            pick: Some(Pick::Message(0)),
        };
        assert_eq!(mail.bill(), Some((JobId(4), open)));
        let now = page(&mail, &registry);
        assert_eq!(now.detail, format!("{first}\n{detail}"));
        assert!(now.keys.contains("Eingabe zahlt"));
        mail.bills.clear();
        let now = page(&mail, &registry);
        assert_eq!(now.detail, format!("{first}\nSie ist bezahlt."));
        assert!(!now.keys.contains("zahlt"));
    }
    for (type_id, object) in &registry.objects {
        if object.interactions.iter().any(|i| i.starts_with("repair.")) {
            for kind in [
                bill_letter(&registry, type_id, SimTime::at(21, 8, 0)),
                overdue(&registry, type_id, MUCH),
            ] {
                let text = house::open_bill(&kind, MUCH, NOW, &registry).unwrap();
                assert!(text.lines().count() <= DETAIL_LINES);
                let fits = text.lines().all(|l| l.chars().count() <= POST_CHARS);
                assert!(fits, "{text}");
            }
        }
    }
}

/// Das Postfach öffnet auf dem, was am meisten drängt. Gelesenes und Erledigtes steht nicht vorn,
/// und wer am kaputten Möbel „P melden“ liest, landet bei ihm.
#[test]
fn oeffnet_auf_dem_dringendsten() {
    let at = SimTime::at(7, 8, 0);
    let notice = MessageKind::Termination {
        contract: CONTRACT,
        arrears: Money(37_896),
        eviction_at: SimTime::at(14, 8, 0),
    };
    let reminder = MessageKind::Reminder {
        contract: CONTRACT,
        arrears: Money(12_425),
        next: None,
    };
    let all = [
        message(5, at, repaired(2, "faucet")),
        message(4, at, broken(1, "radiator")),
        message(3, at, notice),
        message(2, at, reminder),
    ];
    let open = |changes: &dyn Fn(&mut Mail), aimed: Option<u32>| {
        let mut mail = Mail {
            now: NOW,
            rent: Some(PlayerRent {
                eviction_at: Some(SimTime::at(14, 8, 0)),
                ..contract(0, 37_896, DunningStage::Terminated)
            }),
            defects: Some(vec![defect(1, at), defect(2, at)]),
            ordered: BTreeSet::new(),
            house: Vec::new(),
            bills: BTreeMap::new(),
            messages: all.iter().map(|m| (m, true)).collect(),
            pick: None,
        };
        changes(&mut mail);
        mail.most_urgent(aimed.map(ObjectId))
    };
    let message = |id| Some(Pick::Message(id));
    let defect = |id| Some(Pick::Defect(ObjectId(id)));
    let read = |mail: &mut Mail, id| {
        for (_, unread) in mail.messages.iter_mut().filter(|(m, _)| m.id == id) {
            *unread = false;
        }
    };
    let report = |mail: &mut Mail| {
        for d in mail.defects.iter_mut().flatten() {
            d.reported_at = Some(NOW);
        }
    };
    assert_eq!(open(&|_| {}, None), message(3), "die Kündigung");
    // Ein heiles Möbel im Fadenkreuz ändert nichts, ein kaputtes geht vor, bis es gemeldet ist.
    assert_eq!(open(&|_| {}, Some(9)), message(3));
    assert_eq!(open(&|_| {}, Some(2)), defect(2));
    assert_eq!(open(&|m| report(m), Some(2)), message(3));
    // Gelesen: erst der Mangel, dann die Mahnung, dann das Neueste.
    assert_eq!(open(&|m| read(m, 3), None), defect(1));
    let quiet = |m: &mut Mail| {
        read(m, 3);
        report(m);
    };
    assert_eq!(open(&quiet, None), message(2));
    let quieter = |m: &mut Mail| {
        quiet(m);
        read(m, 2);
    };
    assert_eq!(open(&quieter, None), message(5));
    // Alles bezahlt: Kündigung und Mahnung sind erledigt, auch ungelesen.
    let paid = |m: &mut Mail| {
        report(m);
        m.rent = Some(contract(0, 0, DunningStage::None));
    };
    assert_eq!(open(&paid, None), message(5));
    let empty = |m: &mut Mail| {
        m.messages.clear();
        m.defects = None;
    };
    assert_eq!(open(&empty, None), None);
}
