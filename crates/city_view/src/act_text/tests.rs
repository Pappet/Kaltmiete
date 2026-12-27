use super::*;
use crate::act_hud::OFFER_LINES;
use crate::hud::LABEL_SIZE;
use crate::locks::tests::game;
use crate::walk_tests::registry;
use city_core::{Intent, ObjectId, TimeScale, Vec3};
use city_sim::{SimWorld, object_id};

/// Zahl der Zeichen.
fn len(text: &str) -> usize {
    text.chars().count()
}

/// Kein Rest aus der Programmierung: keine ID, kein `{:?}`, kein Bezeichner.
fn assert_plain(text: &str) {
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
    assert_eq!(keys_line(&[]), "");
    assert_eq!(keys_line(std::slice::from_ref(&shut)), "");
    assert_eq!(keys_line(std::slice::from_ref(&free)), CHOOSE_KEY);
    assert_eq!(keys_line(&[shut, free]), CHOOSE_KEYS);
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
    let mut check = |sim: &SimWorld, object: ObjectId| {
        let options: Vec<_> = sim.player_options(object);
        let shown: Vec<_> = options.iter().filter(|o| !o.staff_only).collect();
        assert!(shown.len() < OFFER_LINES, "Platz für die Tasten: {shown:?}");
        for o in &options {
            let row = Row {
                name: registry.interactions[&o.interaction].name.clone(),
                id: o.interaction.clone(),
                price: o.price,
                ticks: o.ticks,
                blocked: o.blocked.as_ref().map(|e| blocked(e, false)),
            };
            if let Some(why) = &row.blocked {
                assert_plain(why);
                assert!(!why.is_empty() && len(why) <= 40, "{why}");
                reasons.insert(why.clone());
            }
            let line = row_line(&row, true);
            assert_plain(&line);
            let width = len(&line) as f32 * 0.602 * LABEL_SIZE + 16.0;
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
    eprintln!("{reasons:?}");
    for want in [
        "besetzt",
        "erst fertig werden",
        "hier nicht erlaubt",
        "kaputt",
        "keine Zutat da",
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
    assert_eq!(blocked(&shut, true), "geschlossen");
    assert_eq!(blocked(&shut, false), "hier nicht erlaubt");
    let broken = InteractionError::ConditionFailed(Condition::NotObjectFlag("broken".into()));
    assert_eq!(blocked(&broken, true), "kaputt");
}

fn event(at: u64, interaction: &str, kind: PlayerEventKind) -> PlayerEvent {
    PlayerEvent {
        at: SimTime::from_ticks(at),
        object: ObjectId(1),
        interaction: interaction.into(),
        kind,
    }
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
    for (type_id, _) in registry.objects.iter() {
        let defect = PlayerDefect {
            type_id: type_id.clone(),
            ..radiator.clone()
        };
        say(&[event(5, "", DefectReported { deadline })], &[defect]);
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
    let mut needs = Needs {
        values: Default::default(),
        updated_at: SimTime::ZERO,
    };
    for (id, v) in [
        ("hunger", 38.9),
        ("thirst", 10.0),
        ("energy", 52.0),
        ("hygiene", 59.2),
        ("bladder", 24.0),
        ("fun", 1.0),
    ] {
        needs.values.insert(id.into(), v);
    }
    let text = purse(Money(25_000), &[], &needs, &registry);
    assert_eq!(
        text,
        "Kasse 250,00 €\nHunger 38 · Durst 10 · Blase 24\nEnergie 52 · Hygiene 59"
    );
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
    for v in needs.values.values_mut() {
        *v = 100.0;
    }
    let text = purse(Money(-1_234_567), &carried, &needs, &registry);
    assert_eq!(
        text,
        "Kasse -12345,67 €\nUnbezahlt: 3 × Lebensmittel\n2 × Frühstück, 1 × Imbiss\n\
         Dabei: 1 × Brot\nHunger 100 · Durst 100\nBlase 100 · Energie 100\nHygiene 100"
    );
    assert!(text.lines().all(|l| len(l) <= PURSE_CHARS));
    // Auch die längste Ware bleibt allein in ihrer Zeile schmal genug.
    for good in registry.goods.keys() {
        let line = format!("Unbezahlt: {}", count(&registry, good, 1));
        assert!(len(&line) <= PURSE_CHARS + 2, "{line}");
        assert_plain(&line);
    }
}
