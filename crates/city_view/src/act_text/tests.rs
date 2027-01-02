use super::*;
use crate::act_hud::OFFER_LINES;
use crate::hud::{CHAR_WIDTH, LABEL_SIZE};
use crate::locks::tests::game;
use crate::walk_tests::registry;
use city_core::{Intent, ObjectId, RepairBy, TimeScale, Vec3};
use city_sim::object_id;
use city_sim::player::RepairError;

/// Zahl der Zeichen.
fn len(text: &str) -> usize {
    text.chars().count()
}

/// Kein Rest aus der Programmierung: keine ID, kein `{:?}`, kein Bezeichner.
pub(crate) fn assert_plain(text: &str) {
    for bad in [
        "#", "`", "{", "\"", "::", "_", "Some", "ObjectId", "AgentId",
    ] {
        assert!(!text.contains(bad), "`{bad}` in: {text}");
    }
}

#[test]
fn dauer_von_bis() {
    let s = |s: u64| s * SimTime::TICKS_PER_SECOND;
    for (from, to, want) in [
        (10, 20, "10–20 s"),
        (20, 60, "20–60 s"),
        (40, 90, "40–90 s"),
        (60, 120, "1–2 min"),
        (900, 1_800, "15–30 min"),
        (1_800, 3_600, "30–60 min"),
        (25_200, 28_800, "7–8 h"),
        (60, 60, "1 min"),
        // Mit Zuschlag je Flasche werden es krumme Zeiten.
        (28, 35, "28–35 s"),
        (608, 615, "11 min"),
    ] {
        assert_eq!(span((s(from), s(to))), want);
    }
    for (left, want) in [
        (0, "noch 0 s"),
        (59, "noch 59 s"),
        (60, "noch 1 min"),
        (61, "noch 2 min"),
        (3_600, "noch 1 h"),
        (26_400, "noch 7 h 20 min"),
    ] {
        assert_eq!(rest(s(left)), want);
    }
    assert_eq!(rest(1), "noch 1 s", "ein halbe Sekunde ist nicht nichts");
}

fn row(id: &str, blocked: Option<&str>) -> Row {
    Row {
        id: id.into(),
        name: "Imbiss nehmen".into(),
        price: Money(300),
        ticks: (20, 40),
        blocked: blocked.map(str::to_owned),
        does: None,
    }
}

#[test]
fn zeile_des_angebots() {
    let mut free = row("a", None);
    assert_eq!(row_line(&free, true), "> Imbiss nehmen · 3,00 € · 10–20 s");
    free.price = Money::ZERO;
    assert_eq!(row_line(&free, false), "  Imbiss nehmen · 10–20 s");
    let shut = row("b", Some("ausverkauft"));
    assert_eq!(
        row_line(&shut, true),
        "> Imbiss nehmen · 3,00 € · 10–20 s – ausverkauft"
    );
    assert_eq!(keys_line(&[], None), "");
    assert_eq!(keys_line(std::slice::from_ref(&shut), Some(0)), "");
    assert_eq!(keys_line(std::slice::from_ref(&free), Some(0)), CHOOSE_KEY);
    assert_eq!(keys_line(std::slice::from_ref(&free), None), PICK_KEY);
    let rows = [shut, free];
    assert_eq!(keys_line(&rows, Some(1)), CHOOSE_KEYS);
    // `E` auf der gesperrten Zeile begänne nichts.
    assert_eq!(keys_line(&rows, Some(0)), SKIP_KEY);
}

/// Stellt den Spieler für die Simulation mitten ins Möbel und rechnet einen Tick.
fn stand(sim: &mut SimWorld, at: Vec3) {
    let pose = Intent::PlayerPose {
        position: at,
        yaw: 0.0,
        pitch: 0.0,
    };
    let now = sim.now();
    sim.push_intent(now, pose).unwrap();
    sim.step();
}

/// Jedes Möbel von `mini`, in seinem Raum und von außerhalb, zu mehreren Zeiten, mit
/// voller Tasche, mitten in einer Interaktion und kaputt: Jeder Grund ist kurz, deutsch
/// und ohne IDs, und das Angebot passt unter das Fadenkreuz.
#[test]
fn gruende_sind_kurz_und_lesbar() {
    let registry = registry();
    let (_, furn) = city_graybox::furnish_registry(&registry, "mini").unwrap();
    let mut reasons = std::collections::BTreeSet::new();
    let mut widest = [0; 2];
    let mut check = |sim: &SimWorld, object: ObjectId| {
        let options: Vec<_> = sim.player_options(object);
        let shown: Vec<_> = options.iter().filter(|o| !o.staff_only).collect();
        assert!(shown.len() < OFFER_LINES, "Platz für die Tasten: {shown:?}");
        for o in &options {
            let hint = if o.too_much { TOO_MUCH } else { "" };
            let row = Row {
                name: registry.interactions[&o.interaction].name.clone() + hint,
                id: o.interaction.clone(),
                price: o.price,
                ticks: o.ticks,
                blocked: o.blocked.as_ref().map(|e| blocked(e, false, SimTime::ZERO)),
                does: None,
            };
            if let Some(why) = &row.blocked {
                assert_plain(why);
                assert!(!why.is_empty() && len(why) <= 40, "{why}");
                reasons.insert(why.clone());
            }
            let line = row_line(&row, true);
            assert_plain(&line);
            if !o.staff_only {
                use InteractionError::{AgentBusy, OutOfReach, RoomInaccessible};
                // Beschäftigt steht kein Angebot da.
                if !matches!(
                    o.blocked,
                    Some(OutOfReach | RoomInaccessible | AgentBusy(_))
                ) {
                    widest[0] = widest[0].max(len(&line));
                }
                widest[1] = widest[1].max(len(&line));
            }
            let width = len(&line) as f32 * CHAR_WIDTH * LABEL_SIZE + 16.0;
            assert!(width < 800.0, "{line}: {width} px");
        }
    };
    let take = |sim: &mut SimWorld, object: ObjectId, interaction: &str| {
        let choice = Intent::ChooseInteraction {
            object,
            interaction: interaction.into(),
        };
        let now = sim.now();
        sim.push_intent(now, choice).unwrap();
        sim.step();
    };
    let at = |key: &str| {
        let b = furn.boxes.iter().find(|b| b.object == key).unwrap();
        let [min, max] = [b.min(), b.max()];
        Vec3::new(
            (min.x + max.x) / 2.0,
            3.0 * f32::from(b.floor) + 1.65,
            (min.z + max.z) / 2.0,
        )
    };
    let kiosk = furn
        .boxes
        .iter()
        .find(|b| b.object_type == "kiosk_display")
        .unwrap()
        .object
        .clone();
    for start in [
        SimTime::at(0, 7, 0),
        SimTime::at(1, 11, 0),
        SimTime::at(1, 12, 55),
    ] {
        let (_, mut sim, _) = crate::load(&game(), start).unwrap();
        for b in &furn.boxes {
            check(&sim, object_id("mini", &b.object));
        }
        for loaded in [false, true] {
            if loaded {
                // Taschen füllen, bis nichts mehr hineinpasst oder der Laden zu ist.
                stand(&mut sim, at(&kiosk));
                for _ in 0..12 {
                    take(&mut sim, object_id("mini", &kiosk), "goods.take_groceries");
                    sim.run_until(sim.now() + 100, true);
                }
            }
            for b in furn.boxes.iter() {
                let object = object_id("mini", &b.object);
                stand(&mut sim, at(&b.object));
                check(&sim, object);
                if loaded {
                    sim.set_object_flag(object, "broken", true);
                    check(&sim, object);
                    sim.set_object_flag(object, "broken", false);
                }
            }
        }
        // Beschäftigt.
        stand(&mut sim, at("a_flat_2_bed"));
        take(&mut sim, object_id("mini", "a_flat_2_bed"), "bed.sleep");
        for b in &furn.boxes {
            check(&sim, object_id("mini", &b.object));
        }
    }
    // Damit rechnet `post_hud` neben dem Postfach.
    assert_eq!(widest, OFFER_CHARS);
    eprintln!("{reasons:?}");
    for want in [
        "besetzt",
        "erst fertig werden",
        "hier nicht erlaubt",
        "kaputt",
        "keine Zutat dabei",
        "nicht in diesem Raum",
        "nichts zu bezahlen",
        "nichts zum Einräumen dabei",
        "nichts zu essen dabei",
        "kein Leergut dabei",
    ] {
        assert!(reasons.contains(want), "{want} fehlt in {reasons:?}");
    }
    assert!(!reasons.contains("gerade nicht möglich"), "{reasons:?}");
    assert!(!reasons.contains("etwas fehlt"), "{reasons:?}");
}

#[test]
fn ladenschluss_heisst_geschlossen() {
    let shut = InteractionError::RoomInaccessible;
    assert_eq!(blocked(&shut, true, SimTime::ZERO), "geschlossen");
    assert_eq!(blocked(&shut, false, SimTime::ZERO), "hier nicht erlaubt");
    let broken = InteractionError::ConditionFailed(Condition::NotObjectFlag("broken".into()));
    assert_eq!(blocked(&broken, true, SimTime::ZERO), "kaputt");
}

fn event(at: u64, interaction: &str, kind: PlayerEventKind) -> PlayerEvent {
    PlayerEvent {
        at: SimTime::from_ticks(at),
        object: ObjectId(1),
        interaction: interaction.into(),
        kind,
    }
}

/// Griffe nach Gegenständen und die Auszahlung am Pfandautomaten (Notiz 0081).
#[test]
fn gegenstaende_und_pfand() {
    use PlayerEventKind::*;
    let registry = registry();
    let say = |events: &[PlayerEvent]| note(events, None, false, &[], &registry);
    let item = city_core::ItemId(3);
    let refused = |error| say(&[event(5, "item.pick_up", ItemRejected { item, error })]).unwrap();
    assert_eq!(say(&[event(5, "item.pick_up", ItemUsed { item })]), None);
    assert!(refused(InteractionError::OutOfReach).contains("zu weit weg"));
    let full = GoodsError::NoCarrySpace {
        good: "beer".into(),
    };
    assert!(refused(InteractionError::Goods(full)).contains("Hände und Tasche voll"));
    let amount = city_core::Money(125);
    let paid = [
        event(5, "", DepositPaid { amount }),
        event(5, "deposit.return", Finished),
    ];
    assert_eq!(say(&paid).unwrap(), "1,25 € Pfand bekommen");
}

#[test]
fn meldungen() {
    use PlayerEventKind::*;
    let registry = registry();
    let say = |events: &[PlayerEvent], quit: Option<u64>| {
        let text = note(events, quit.map(SimTime::from_ticks), false, &[], &registry);
        if let Some(text) = &text {
            assert_plain(text);
            assert!(text.lines().all(|l| len(l) <= 80), "{text}");
        }
        text
    };
    let back = |at, reason| {
        let kind = GoodsReturned {
            good: "groceries".into(),
            qty: 2,
            reason,
        };
        event(at, "", kind)
    };
    assert_eq!(say(&[], None), None);
    let ends_at = SimTime::from_ticks(9);
    assert_eq!(
        say(&[event(5, "bed.sleep", Started { ends_at })], None),
        None
    );
    assert_eq!(
        say(&[event(5, "checkout.pay", Queued { ahead: 0 })], None),
        None
    );
    let done = event(5, "checkout.pay", Finished);
    assert_eq!(
        say(std::slice::from_ref(&done), None).as_deref(),
        Some("Fertig: Bezahlen an der Kasse")
    );
    let no = event(
        5,
        "bed.sleep",
        Rejected(InteractionError::SlotOccupied {
            slot: "sleep".into(),
            by: city_core::AgentId(7),
        }),
    );
    assert_eq!(say(&[no], None).as_deref(), Some("Geht nicht: besetzt"));
    // Mit der Taste braucht es keinen Grund, sonst schon.
    let left = event(5, "stove.cook", Aborted(AbortReason::PlayerAborted));
    let left = std::slice::from_ref(&left);
    let plain = "Abgebrochen: Kochen und essen";
    assert_eq!(say(left, Some(5)).as_deref(), Some(plain));
    for quit in [None, Some(4)] {
        let want = format!("{plain} – Raum verlassen");
        assert_eq!(say(left, quit), Some(want));
    }
    // Ladenschluss in der Schlange: ein Grund, darunter die Ware. Der Tick davor zählt
    // nicht mehr.
    let closing = AbortReason::ShopClosing;
    let events = [
        event(4, "faucet.drink", Finished),
        event(5, "checkout.pay", Aborted(closing)),
        back(5, closing),
    ];
    assert_eq!(
        say(&events, None).as_deref(),
        Some(
            "Abgebrochen: Bezahlen an der Kasse – Laden schließt\n\
             Zurückgelegt: 2 × Lebensmittel"
        )
    );
    assert_eq!(
        say(&events[2..], None).as_deref(),
        Some("Zurückgelegt: 2 × Lebensmittel – Laden schließt")
    );
    let dropped = [back(5, AbortReason::PlayerAborted)];
    let want = "Zurückgelegt: 2 × Lebensmittel";
    assert_eq!(say(&dropped, Some(5)).as_deref(), Some(want));
}

/// In der Kneipe (Notiz 0108): das Glas zu viel und was stehen bleibt.
#[test]
fn meldungen_in_der_kneipe() {
    use PlayerEventKind::*;
    let registry = registry();
    let say = |events: &[PlayerEvent]| {
        let text = note(events, None, false, &[], &registry).unwrap();
        assert_plain(&text);
        text
    };
    let left = |good: &str, closing| {
        let good = good.to_owned();
        let qty = 1;
        event(5, "", ServingLeft { good, qty, closing })
    };
    let done = [
        event(5, "pub.sit", DrankTooMuch),
        event(5, "pub.sit", Finished),
    ];
    let too_much = "Das war eins zu viel\nDas gibt einen Kater";
    assert_eq!(say(&done), too_much);
    // Im Zeitraffer kommt im selben Bild oft noch etwas.
    let later = [done[0].clone(), event(9, "faucet.drink", Finished)];
    assert!(say(&later).starts_with(too_much), "{}", say(&later));
    let gone = [
        event(5, "pub.sit", Aborted(AbortReason::PlayerAborted)),
        left("pub_beer", false),
        left("pub_meal", false),
    ];
    assert_eq!(
        say(&gone),
        "Abgebrochen: In der Kneipe sitzen – Raum verlassen\n\
         Stehen gelassen: 1 × Bier vom Fass, 1 × Bulette mit Salat"
    );
    let shut = [left("pub_coffee", true)];
    assert_eq!(say(&shut), "Geschlossen, abgeräumt: 1 × Tasse Kaffee");
}

/// Was er zur Stelle liest, von der Bewerbung bis zum Feierabend.
#[test]
fn meldungen_zur_stelle() {
    use PlayerEventKind::*;
    let registry = registry();
    let say = |events: &[PlayerEvent]| {
        let text = note(events, None, false, &[], &registry).unwrap();
        assert_plain(&text);
        assert!(text.lines().all(|l| len(l) <= 45), "{text}");
        text
    };
    let one = |kind| say(&[event(5, "", kind)]);
    let first = SimTime::at(2, 7, 0);
    // Neben dem Ergebnis steht kein „Fertig“.
    let hired = [
        event(5, "job.apply", Hired { first }),
        event(5, "job.apply", Finished),
    ];
    assert_eq!(
        say(&hired),
        "Du hast die Stelle\nDeine erste Schicht: Mi 07:00"
    );
    let quit = [event(5, "job.quit", Quit), event(5, "job.quit", Finished)];
    assert_eq!(say(&quit), "Du hast gekündigt");
    let ends_at = SimTime::at(2, 13, 0);
    let started = |here| one(ShiftStarted { ends_at, here });
    assert_eq!(
        started(true),
        "Deine Schicht beginnt, bis 13:00\nKassiere an der Theke"
    );
    assert_eq!(
        started(false),
        "Deine Schicht hat begonnen, bis 13:00\nDu fehlst"
    );
    let ended = |worked, cents, bonus| {
        let (pay, bonus) = (Money(cents), Money(bonus));
        say(&[
            event(5, "checkout.pay", Aborted(AbortReason::PlayerAborted)),
            event(5, "", ShiftEnded { worked, pay, bonus }),
        ])
    };
    assert_eq!(
        ended(6 * SimTime::TICKS_PER_HOUR, 5_300, 0),
        "Feierabend: 6 h, 53,00 €\nGeld gibt es montags"
    );
    assert_eq!(
        ended(6 * SimTime::TICKS_PER_HOUR, 5_830, 530),
        "Feierabend: 6 h, 58,30 €\nDavon 5,30 € Bonus fürs Kassieren\nGeld gibt es montags"
    );
    assert_eq!(ended(0, 0, 0), "Du hast deine Schicht verpasst");
    assert_eq!(
        one(ShiftSick),
        "Du bist krankgemeldet\nHeute hast du keine Schicht"
    );
    let until = SimTime::at(11, 0, 0);
    let why = |now| blocked(&InteractionError::NotHiring { until }, false, now);
    assert_eq!(why(SimTime::at(8, 9, 0)), "frühestens in 3 Tagen wieder");
    assert_eq!(why(SimTime::at(10, 23, 0)), "frühestens morgen wieder");
}

/// Beide Antworten auf eine Mängelmeldung, auch zusammen mit einer anderen im selben Tick.
#[test]
fn antwort_auf_eine_maengelmeldung() {
    use PlayerEventKind::*;
    let registry = registry();
    let at = SimTime::from_ticks(5);
    let radiator = PlayerDefect {
        object: ObjectId(1),
        type_id: "radiator".into(),
        since: at,
        reported_at: Some(at),
        deadline: None,
    };
    let say = |events: &[PlayerEvent], defects: &[PlayerDefect]| {
        let text = note(events, None, false, defects, &registry).unwrap();
        assert_plain(&text);
        assert!(text.lines().all(|l| len(l) <= 45), "{text}");
        text
    };
    let deadline = Some(SimTime::at(1, 9, 0));
    let done = event(5, "", DefectReported { deadline });
    let known = std::slice::from_ref(&radiator);
    let good = "Mangel gemeldet: Heizkörper\nDie Reparatur wird bis Di 09:00 beauftragt";
    assert_eq!(say(std::slice::from_ref(&done), known), good);
    assert_eq!(
        say(&[event(5, "", DefectReported { deadline: None })], known),
        "Mangel gemeldet: Heizkörper\nEinen Termin gibt es nicht"
    );
    // Ein anderes Objekt oder im selben Tick repariert: kein falscher Name.
    let other = PlayerDefect {
        object: ObjectId(2),
        ..radiator.clone()
    };
    assert_eq!(
        say(std::slice::from_ref(&done), &[other]),
        "Mangel gemeldet\nDie Reparatur wird bis Di 09:00 beauftragt"
    );
    let drunk = event(5, "faucet.drink", Finished);
    let name = &registry.interactions["faucet.drink"].name;
    assert_eq!(
        say(&[drunk.clone(), done], known),
        format!("Fertig: {name}\n{good}")
    );
    for (error, want) in [
        (ReportError::NoDefect, "Geht nicht: dort ist nichts kaputt"),
        (ReportError::NotYourHome, "Geht nicht: nicht deine Wohnung"),
        (ReportError::AlreadyReported, "Geht nicht: schon gemeldet"),
    ] {
        let no = event(5, "", ReportRejected(error));
        assert_eq!(say(std::slice::from_ref(&no), known), want);
        assert_eq!(
            say(&[drunk.clone(), no], known),
            format!("Fertig: {name}\n{want}")
        );
    }
    // Jedes Möbel, das kaputtgehen kann, passt in die Zeile.
    for type_id in registry.objects.keys() {
        let defect = PlayerDefect {
            type_id: type_id.clone(),
            ..radiator.clone()
        };
        say(&[event(5, "", DefectReported { deadline })], &[defect]);
    }
}

/// Die Antwort auf jede Entscheidung über einen Mangel in seinem Haus.
#[test]
fn entscheidung_ueber_einen_mangel() {
    let registry = registry();
    let needed = city_core::Money(7_900);
    for (kind, want) in [
        (
            PlayerEventKind::RepairDecided {
                by: RepairBy::Craftsman,
            },
            "Der Handwerker ist beauftragt\nDie Rechnung kommt nach der Reparatur",
        ),
        (
            PlayerEventKind::RepairDecided {
                by: RepairBy::Myself,
            },
            "Du reparierst es selbst\nWerkzeug und Ersatzteile gibt es im Kiosk",
        ),
        (
            PlayerEventKind::RepairRejected(RepairError::TooExpensive { needed }),
            "Geht nicht: du brauchst 79,00 € auf dem Konto",
        ),
        (
            PlayerEventKind::RepairRejected(RepairError::TooManyUnpaid),
            "Geht nicht: die letzte Reparatur ist noch nicht bezahlt",
        ),
        (
            PlayerEventKind::RepairRejected(RepairError::Overdue),
            "Geht nicht: erst die überfällige Rechnung zahlen",
        ),
        (
            PlayerEventKind::DefectFound,
            "Hier ist etwas kaputt\nWer es repariert, entscheidest du im Postfach",
        ),
        (
            PlayerEventKind::BillPaid {
                paid: needed,
                open: city_core::Money(1),
            },
            "79,00 € gezahlt\nOffen sind noch 0,01 €",
        ),
        (
            PlayerEventKind::RepairRejected(RepairError::AlreadyOrdered),
            "Geht nicht: der Handwerker ist schon unterwegs",
        ),
        (
            PlayerEventKind::RepairRejected(RepairError::NoDefect),
            "Geht nicht: dort ist nichts mehr kaputt",
        ),
        (
            PlayerEventKind::RepairRejected(RepairError::NoCraftsman),
            "Geht nicht: das macht kein Handwerker",
        ),
    ] {
        let text = note(&[event(5, "", kind)], None, false, &[], &registry).unwrap();
        assert_plain(&text);
        assert_eq!(text, want);
    }
}

#[test]
fn laufende_interaktion() {
    let registry = registry();
    let t = SimTime::from_ticks;
    let task = |interaction: &str, phase| PlayerTask {
        object: ObjectId(1),
        interaction: interaction.into(),
        phase,
    };
    let at = |now, tps| Pace {
        now: t(now),
        fraction: 0.0,
        ticks_per_second: tps,
        counts_looking: tps == Some(30),
    };
    let x1 = TimeScale::X1.ticks_per_real_second();
    assert_eq!(x1, Some(30));
    let cook = task(
        "stove.cook",
        PlayerPhase::Running {
            started_at: t(1_000),
            ends_at: t(3_000),
        },
    );
    let (text, part) = progress(&cook, at(1_500, x1), &registry);
    assert_eq!(text, "Kochen und essen · noch 13 min");
    assert_eq!(part, Some(0.25));
    let half = Pace {
        fraction: 0.5,
        ..at(1_999, x1)
    };
    assert!((progress(&cook, half, &registry).1.unwrap() - 0.49975).abs() < 1e-6);
    for (now, want) in [(900, 0.0), (3_000, 1.0), (4_000, 1.0)] {
        assert_eq!(progress(&cook, at(now, x1), &registry).1, Some(want));
    }

    let wait = task(
        "checkout.pay",
        PlayerPhase::AwaitingPartners { until: t(1) },
    );
    let want = "Bezahlen an der Kasse · wartet auf Bedienung";
    assert_eq!(progress(&wait, at(0, x1), &registry), (want.into(), None));

    let queue = |ahead| {
        let idle_at = t(900);
        task("checkout.pay", PlayerPhase::Queued { ahead, idle_at })
    };
    let line = |ahead, now, tps| progress(&queue(ahead), at(now, tps), &registry).0;
    assert_eq!(line(2, 0, x1), "In der Schlange · 2 vor dir");
    let first = "In der Schlange · du bist gleich dran";
    assert_eq!(line(0, 600, x1), first, "zehn Sekunden sind noch genug");
    // Echtsekunden nach Tempo, umsehen hilft nur bei 1×.
    let soon = format!("{first}\nPlatz verfällt in 8 s");
    assert_eq!(line(0, 670, x1), format!("{soon} – umsehen"));
    let x5 = TimeScale::X5.ticks_per_real_second();
    assert_eq!(line(0, 0, x5), format!("{first}\nPlatz verfällt in 6 s"));
    assert_eq!(line(0, 899, None), first);
}

#[test]
fn zeile_des_spielers() {
    let registry = registry();
    assert_eq!(purse(Money(25_000), &[], &registry), "Konto 250,00 €");
    let item = |good: &str, qty, unpaid| Carried {
        good: good.into(),
        qty,
        unpaid,
    };
    let carried = [
        item("groceries", 1, true),
        item("breakfast", 2, true),
        item("bread", 1, false),
        item("groceries", 2, true),
        item("snack", 1, true),
    ];
    let text = purse(Money(-1_234_567), &carried, &registry);
    assert_eq!(
        text,
        "Konto -12345,67 €\nUnbezahlt: 3 × Lebensmittel\n2 × Frühstück, 1 × Imbiss\n\
         Dabei: 1 × Brot"
    );
    assert!(text.lines().all(|l| len(l) <= PURSE_CHARS));
    // Auch die längste Ware bleibt allein in ihrer Zeile schmal genug.
    for good in registry.goods.keys() {
        let line = format!("Unbezahlt: {}", count(&registry, good, 1));
        assert!(len(&line) <= PURSE_CHARS + 2, "{line}");
        assert_plain(&line);
    }
}

/// Die Stufen wechseln genau an der Schwelle der Kurve, mit den Werten des echten Contents.
#[test]
fn stufen_der_beduerfnisse() {
    use NeedLevel::*;
    let registry = registry();
    let sim = SimWorld::new(1, &registry);
    let rows = |value: f32| {
        let values = NEEDS.map(|id| (id.to_owned(), value));
        let needs = Needs {
            values: values.into(),
            updated_at: SimTime::ZERO,
        };
        need_rows(&needs, &sim, &registry)
    };
    // Letzter ganzer Wert, der noch knapp und noch kritisch ist.
    let limits = [(40, 22), (44, 27), (35, 21), (35, 20), (22, 0)];
    for value in 0..=100_u8 {
        for ((row, id), (low, critical)) in rows(value.into()).iter().zip(NEEDS).zip(limits) {
            let want = match value {
                v if v <= critical => Critical,
                v if v <= low => Low,
                _ => Fine,
            };
            assert_eq!((row.level, row.percent), (want, value), "{id} {value}");
            // Rot heißt: Hier endet auch ein Zeitraffer.
            let halts = sim.need_is_critical(id, value.into());
            assert_eq!(halts, want == Critical, "{id} {value}");
        }
    }
    let names = rows(50.0).into_iter().map(|r| r.name);
    assert_eq!(
        names.collect::<Vec<_>>(),
        ["Hunger", "Durst", "Blase", "Energie", "Hygiene"]
    );
    let labels = |value| rows(value).iter().map(NeedRow::label).collect::<Vec<_>>();
    assert_eq!(labels(21.0)[..2], ["!Hunger", "!Durst"]);
    assert_eq!(labels(23.0)[..2], ["Hunger", "!Durst"]);
    // Auch mit „!“ passt der Name vor den Balken (`act_hud`: 63 Pixel).
    let width = |l: String| len(&l) as f32 * CHAR_WIDTH * LABEL_SIZE;
    assert!(labels(0.0).into_iter().all(|l| width(l) <= 63.0));
    // Abgerundet, und nie über den Rand.
    assert_eq!(rows(99.9)[0].percent, 99);
    assert_eq!(rows(120.0)[0].percent, 100);
    assert_eq!(rows(-1.0)[0].percent, 0);
    // Hygiene ist bis kurz vor null nur knapp. Der Balken zeigt trotzdem Gelb.
    for (value, level, fill) in [
        (0.0, Critical, 0),
        (0.05, Low, 6),
        (0.99, Low, 6),
        (5.0, Low, 6),
        (7.0, Low, 7),
        (22.0, Low, 22),
        (23.0, Fine, 23),
    ] {
        let hygiene = &rows(value)[4];
        assert_eq!((hygiene.level, hygiene.fill()), (level, fill), "{value}");
    }
    assert_eq!(rows(3.0)[0].fill(), 3, "Kritisches bleibt, wie es ist");
}

#[test]
fn status_mit_restdauer() {
    let registry = registry();
    let (hour, day) = (SimTime::TICKS_PER_HOUR, SimTime::TICKS_PER_DAY);
    let line = |id: &str, remaining: u64| status(&[(id.to_owned(), remaining)], &registry);
    for (remaining, want) in [
        (4 * day, "noch etwa 4 Tage"),
        (3 * day - 1, "noch etwa 3 Tage"),
        (day + day / 4, "noch etwa 1 Tag"),
        (day, "noch etwa 1 Tag"),
        (day - 1, "noch etwa 24 h"),
        (5 * hour + 1, "noch etwa 5 h"),
        (hour, "noch etwa 1 h"),
        (hour - 1, "bald vorbei"),
        (0, "bald vorbei"),
    ] {
        assert_eq!(line("cold", remaining), format!("Erkältung · {want}"));
    }
    // Bei Erschöpfung fehlt Schlaf, das ist keine Uhrzeit.
    for (remaining, want) in [(6 * hour, 6), (5 * hour + 1, 6), (1, 1), (0, 1)] {
        let want = format!("Erschöpfung · noch {want} h Schlaf");
        assert_eq!(line("exhaustion", remaining), want);
    }
    // Woher der Kater kommt, steht dabei (Notiz 0107).
    let hangover = line("hangover", 9 * hour);
    assert_eq!(hangover, "Kater, zu viel getrunken\nnoch etwa 9 h");
    assert_eq!(status(&[], &registry), "");
    let both = [("cold".to_owned(), day), ("exhaustion".to_owned(), hour)];
    assert_eq!(status(&both, &registry).lines().count(), 2);
    for (id, def) in &registry.status_effects {
        let hours = match def.end {
            StatusEnd::Duration { max_hours, .. } => max_hours,
            StatusEnd::Sleep { hours } => hours,
        };
        let longest = (hours * hour as f32) as u64;
        for remaining in (0..=longest).step_by(hour as usize / 2) {
            let text = line(id, remaining);
            for line in text.lines() {
                assert_plain(line);
                assert!(len(line) <= PURSE_CHARS, "{line}");
            }
        }
    }
}
