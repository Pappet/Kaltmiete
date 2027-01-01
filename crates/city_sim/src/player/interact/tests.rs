//! Wahl und Abbruch in der Bruchbude von `mini`.

use super::super::tests::{START, pose, registry, stand_in, with_player};
use super::*;
use crate::components::Needs;
use crate::goods::Items;
use crate::maintenance::{DefectReport, OwnerPolicies, ceil_to_grid};
use crate::objects::{ActiveInteraction, ObjectState};
use crate::population::object_id;
use crate::tasks::TaskPenalties;
use city_core::rules::Condition;
use city_core::{Intent, Vec3};

/// Dienstagmittag: Läden offen, Bewohner unterwegs.
const NOON: SimTime = SimTime::at(1, 12, 0);

fn obj(key: &str) -> ObjectId {
    object_id("mini", key)
}

fn choose(sim: &mut SimWorld, at: SimTime, object: ObjectId, interaction: &str) {
    let intent = Intent::ChooseInteraction {
        object,
        interaction: interaction.into(),
    };
    sim.push_intent(at, intent).unwrap();
}

fn abort_at(sim: &mut SimWorld, at: SimTime) {
    sim.push_intent(at, Intent::AbortInteraction).unwrap();
}

fn kinds(sim: &mut SimWorld) -> Vec<PlayerEventKind> {
    let events = sim.drain_player_events();
    events.into_iter().map(|e| e.kind).collect()
}

/// Wählt jetzt und liefert die Antwort.
fn answer(sim: &mut SimWorld, object: ObjectId, interaction: &str) -> PlayerEventKind {
    choose(sim, sim.now(), object, interaction);
    sim.step();
    let mut events = sim.drain_player_events();
    assert_eq!(events.len(), 1, "genau eine Antwort: {events:?}");
    let event = events.remove(0);
    assert_eq!(
        (event.object, event.interaction.as_str()),
        (object, interaction)
    );
    event.kind
}

/// Beginnt eine Interaktion und liefert ihr Ende.
fn start(sim: &mut SimWorld, object: ObjectId, interaction: &str) -> SimTime {
    match answer(sim, object, interaction) {
        PlayerEventKind::Started { ends_at } => ends_at,
        other => panic!("`{interaction}`: {other:?}"),
    }
}

fn at_noon() -> (SimWorld, Entity) {
    let (mut sim, player) = with_player(&registry(), &START);
    sim.run_until(NOON, true);
    (sim, player)
}

fn slots_used(sim: &SimWorld, object: ObjectId) -> usize {
    let entity = sim.world().resource::<ObjectIndex>().0[&object];
    let state = sim.world().get::<ObjectState>(entity).unwrap();
    state.occupied_slots.len()
}

/// Zutat holen und kochen: dieselbe Wirkung wie bei Bewohnern, eine Portion
/// weniger.
#[test]
fn kochen_mit_zutat() {
    let (mut sim, player) = at_noon();
    let (fridge, stove) = (obj("a_flat_2_fridge"), obj("a_flat_2_stove"));
    assert!(matches!(
        answer(&mut sim, stove, "stove.cook"),
        PlayerEventKind::Rejected(InteractionError::Goods(_))
    ));
    let end = start(&mut sim, fridge, "pantry.take");
    sim.run_until(end + 1, true);
    assert_eq!(kinds(&mut sim), [PlayerEventKind::Finished]);
    let before = sim.needs_now(player).unwrap().values["hunger"];
    let end = start(&mut sim, stove, "stove.cook");
    sim.run_until(end + 1, true);
    assert_eq!(kinds(&mut sim), [PlayerEventKind::Finished]);
    let gain = sim.needs_now(player).unwrap().values["hunger"] - before;
    assert!((60.0..=65.0).contains(&gain), "Hunger +{gain}");
    let items = sim.world().resource::<Items>();
    assert_eq!(items.carried_by(sim.player().unwrap()).count(), 0);
    let left: u32 = items.in_object(fridge).map(|(_, i)| i.qty).sum();
    assert_eq!(left, 2);
    assert_eq!(slots_used(&sim, stove), 0);
}

/// Kochen und Bezahlen dauern, kosten und wirken bei ihm wie bei einem Bewohner: Derselbe
/// Agent beginnt dieselben Tasks einmal als Spieler und einmal ohne die Marke im Modus
/// der Bewohner.
#[test]
fn gleiche_dauer_preise_und_wirkung() {
    let run = |resident: bool| {
        let (mut sim, player) = at_noon();
        let id = sim.player().unwrap();
        let mut trace = Vec::new();
        for (place, object, interaction) in [
            ("a_flat_2_room", obj("a_flat_2_fridge"), "pantry.take"),
            ("a_flat_2_room", obj("a_flat_2_stove"), "stove.cook"),
            ("kiosk_shop", obj("kiosk_display_2"), "goods.take_groceries"),
            ("kiosk_shop", obj("kiosk_counter_1"), "checkout.pay"),
        ] {
            stand_in(&mut sim, place);
            sim.step();
            // Vor dem Regal steht vielleicht gerade jemand.
            let choice = loop {
                match check(sim.world(), player, object, interaction) {
                    Err(InteractionError::SlotOccupied { .. }) => sim.step(),
                    found => break found.unwrap_or_else(|e| panic!("`{interaction}`: {e:?}")),
                }
            };
            let world = sim.world_mut();
            // Zwischen Regal und Kasse trägt nur der Spieler Ware ohne Task. Das Nehmen
            // bleibt deshalb seins; Bewohner nehmen im selben Task, in dem sie zahlen.
            let resident = resident && interaction != "goods.take_groceries";
            if resident {
                world.entity_mut(player).remove::<PlayerControlled>();
            }
            let access = agent_access(world, player);
            assert_eq!(
                auto_mode(world, player),
                [ExecutionMode::PlayerAuto, ExecutionMode::Npc][usize::from(resident)]
            );
            begin_task(world, id, player, choice, &access);
            crate::queues::settle_queues(world);
            let begun = sim.now();
            let mut span = None;
            loop {
                let active = sim.world().get::<ActiveInteraction>(player);
                match (active, span) {
                    (Some(active), _) => span = Some((active.started_at, active.ends_at)),
                    (None, Some(_)) => break,
                    (None, None) => {}
                }
                assert!(sim.now() < begun + SimTime::TICKS_PER_HOUR, "{interaction}");
                let last = span.is_some_and(|(_, end)| end == sim.now());
                if last && resident {
                    sim.world_mut().entity_mut(player).insert(PlayerControlled);
                }
                sim.step();
            }
            let needs = sim.player_needs().unwrap().values;
            trace.push((
                interaction,
                span,
                sim.player_funds(),
                sim.player_carried(),
                needs,
            ));
        }
        trace
    };
    let (player, resident) = (run(false), run(true));
    for (a, b) in player.iter().zip(&resident) {
        assert_eq!((a.0, a.1, a.2, &a.3), (b.0, b.1, b.2, &b.3));
        for (need, value) in &a.4 {
            assert!((value - b.4[need]).abs() < 0.01, "{}: {need}", a.0);
        }
    }
    let funds: Vec<_> = player.iter().map(|t| t.2.unwrap()).collect();
    assert_eq!(funds[2] - funds[3], Money(250), "Lebensmittel");
    let gain = player[1].4["hunger"] - player[0].4["hunger"];
    assert!(gain > 55.0, "gekocht: +{gain}");
}

/// Gegenstands-Interaktionen bietet kein Objekt an, und die Wahl nennt immer ein
/// Objekt: Der Spieler bekommt auf jede genau eine Absage, und nichts ändert sich.
#[test]
fn gegenstaende_werden_abgelehnt() {
    const ITEM: [&str; 6] = [
        "item.pick_up",
        "item.put_down",
        "item.discard",
        "item.put_into",
        "item.stow",
        "item.consume",
    ];
    let [(mut sim, player), (mut untouched, _)] = [at_noon(), at_noon()];
    let home = place_of_player(&sim);
    for sim in [&mut sim, &mut untouched] {
        sim.place_loose_for_test("snack", None, home, SimTime(0));
    }
    let fridge = obj("a_flat_2_fridge");
    let offered = sim.player_options(fridge);
    assert!(offered.iter().all(|o| !o.interaction.starts_with("item.")));
    for interaction in ITEM {
        let known = &sim.world().resource::<ObjectCatalog>().interactions;
        assert!(known.contains_key(interaction));
        let refused = PlayerEventKind::Rejected(InteractionError::InteractionNotOffered {
            object_type: "fridge".into(),
            interaction: interaction.into(),
        });
        assert_eq!(answer(&mut sim, fridge, interaction), refused);
        let nothing = PlayerEventKind::Rejected(InteractionError::ObjectNotFound);
        assert_eq!(answer(&mut sim, ObjectId::NONE, interaction), nothing);
    }
    assert!(sim.world().get::<CurrentTask>(player).is_none());
    // Wann zuletzt eine Eingabe kam, steht im Hash: hier ein Abbruch ohne Wirkung.
    let last = SimTime(sim.now().ticks() - 1);
    abort_at(&mut untouched, last);
    untouched.run_until(sim.now(), false);
    assert_eq!(sim.state_hash(), untouched.state_hash());
}

/// Der Ablauf selbst kennt den Modus des Spielers: Ein Task am Gegenstand läuft
/// und schließt ab wie bei Bewohnern, er lässt sich nur noch nicht wählen.
#[test]
fn task_am_gegenstand_laeuft() {
    let (mut sim, player) = at_noon();
    let id = sim.player().unwrap();
    let home = place_of_player(&sim);
    let item = sim.place_loose_for_test("snack", None, home, SimTime(0));
    let world = sim.world_mut();
    let access = agent_access(world, player);
    let choice = TaskChoice {
        task_id: "item.pick_up".into(),
        bindings: BTreeMap::from([(OBJECT_BINDING.to_owned(), Binding::Item(item))]),
        first_target: None,
    };
    let BeginOutcome::Interacting { ends_at } = begin_task(world, id, player, choice, &access)
    else {
        panic!("beginnt nicht");
    };
    sim.run_until(ends_at + 1, true);
    assert_eq!(
        kinds(&mut sim),
        [
            PlayerEventKind::Started { ends_at },
            PlayerEventKind::Finished
        ]
    );
    let held = sim.world().resource::<Items>().carried_by(id);
    assert_eq!(held.map(|(i, _)| i).collect::<Vec<_>>(), [item]);
}

/// Abbruch im Schlaf: Erholung anteilig, kein Abschluss, Bett frei, kein Malus.
#[test]
fn abbruch_wirkt_anteilig() {
    let (mut sim, player) = at_noon();
    let bed = obj("a_flat_2_bed");
    sim.world_mut()
        .get_mut::<Needs>(player)
        .unwrap()
        .values
        .extend([("energy".to_owned(), 20.0), ("comfort".to_owned(), 30.0)]);
    let before = sim.needs_now(player).unwrap().values;
    start(&mut sim, bed, "bed.sleep");
    let wake = sim.now() + 2 * SimTime::TICKS_PER_HOUR;
    abort_at(&mut sim, wake);
    sim.run_until(wake + 1, true);
    assert_eq!(
        kinds(&mut sim),
        [PlayerEventKind::Aborted(AbortReason::PlayerAborted)]
    );
    let after = sim.needs_now(player).unwrap().values;
    // +12 je Stunde im Schlaf, −4 Abbau.
    let gain = after["energy"] - before["energy"];
    assert!((15.0..=17.0).contains(&gain), "Energie +{gain}");
    assert!(after["comfort"] <= before["comfort"], "Abschlusswirkung");
    assert_eq!(slots_used(&sim, bed), 0);
    let world = sim.world();
    assert!(world.get::<CurrentTask>(player).is_none());
    assert!(world.get::<ActiveInteraction>(player).is_none());
    assert!(world.get::<TaskPenalties>(player).is_none());

    // Ohne laufende Interaktion ohne Wirkung und ohne Antwort.
    abort_at(&mut sim, wake + 5);
    sim.run_until(wake + 6, true);
    assert_eq!(kinds(&mut sim), []);
}

/// Jede Ablehnung nennt ihren Grund und ändert nichts.
#[test]
fn ablehnungen_mit_grund() {
    use PlayerEventKind::Rejected;
    let (mut sim, player) = at_noon();
    let toilet = obj("a_flat_2_toilet");
    let bed = obj("a_flat_2_bed");
    let id = sim.player().unwrap();
    assert_eq!(
        answer(&mut sim, ObjectId(1), "bed.sleep"),
        Rejected(InteractionError::ObjectNotFound)
    );
    assert_eq!(
        answer(&mut sim, obj("kiosk_counter_1"), "checkout.pay"),
        Rejected(InteractionError::OutOfReach)
    );
    assert!(matches!(
        answer(&mut sim, bed, "stove.cook"),
        Rejected(InteractionError::InteractionNotOffered { .. })
    ));
    // Selbst reparieren darf er nur im eigenen Haus (Notiz 0097).
    assert_eq!(
        answer(&mut sim, obj("a_flat_2_radiator"), "repair.radiator"),
        Rejected(InteractionError::ConditionFailed(Condition::MayModify))
    );
    // An der Theke ginge er damit an der Schlange der Kasse vorbei.
    stand_in(&mut sim, "kiosk_shop");
    assert!(matches!(
        answer(&mut sim, obj("kiosk_counter_1"), "counter.handover"),
        Rejected(InteractionError::ModeNotAllowed { .. })
    ));
    stand_in(&mut sim, "a_flat_2_room");
    assert!(sim.world().get::<CurrentTask>(player).is_none());

    // Beschäftigt: Die neue Wahl ersetzt die laufende nicht.
    let end = start(&mut sim, bed, "bed.sleep");
    assert_eq!(
        answer(&mut sim, bed, "bed.sleep"),
        Rejected(InteractionError::AgentBusy(id))
    );
    let active = sim.world().get::<ActiveInteraction>(player).unwrap();
    assert_eq!(active.ends_at, end);
    let now = sim.now();
    abort_at(&mut sim, now);
    sim.step();
    kinds(&mut sim);

    // Defekt.
    assert!(sim.set_object_flag(bed, "broken", true));
    assert_eq!(
        answer(&mut sim, bed, "bed.sleep"),
        Rejected(InteractionError::ConditionFailed(Condition::NotObjectFlag(
            "broken".into()
        )))
    );

    // Von jemand anderem belegt.
    stand_in(&mut sim, "a_flat_2_bath");
    let entity = sim.world().resource::<ObjectIndex>().0[&toilet];
    let mut state = sim.world_mut().get_mut::<ObjectState>(entity).unwrap();
    state.occupied_slots.insert("use".into(), AgentId(7));
    assert_eq!(
        answer(&mut sim, toilet, "toilet.use"),
        Rejected(InteractionError::SlotOccupied {
            slot: "use".into(),
            by: AgentId(7)
        })
    );
}

/// Der Zugang gilt wie für Bewohner: nichts in fremden Wohnungen und
/// Personalräumen, im Laden nur zu Öffnungszeiten, auch wer schon drin steht.
#[test]
fn zugang_wie_bewohner() {
    let (mut sim, _) = at_noon();
    let closed = PlayerEventKind::Rejected(InteractionError::RoomInaccessible);
    stand_in(&mut sim, "a_flat_1_bath");
    assert_eq!(
        answer(&mut sim, obj("a_flat_1_toilet"), "toilet.use"),
        closed
    );
    stand_in(&mut sim, "bakery_staff_room");
    let table = obj("bakery_staff_table");
    assert_eq!(answer(&mut sim, table, "staff.meal"), closed);

    // Das Nachbarbett durch die Wand.
    stand_in(&mut sim, "a_flat_2_room");
    assert_eq!(
        answer(&mut sim, obj("a_flat_1_bed_1"), "bed.sleep"),
        PlayerEventKind::Rejected(InteractionError::OutOfReach)
    );
    // Abgeschlossen gilt auch für die eigene Wohnung, wie bei Bewohnern.
    let home = place_of_player(&sim);
    sim.set_place_locked(home, true);
    assert_eq!(answer(&mut sim, obj("a_flat_2_bed"), "bed.sleep"), closed);
    sim.set_place_locked(home, false);

    stand_in(&mut sim, "kiosk_shop");
    let table = object_with(&sim, "kiosk_shop", "standing_table");
    let open = answer(&mut sim, table, "food.eat_out");
    assert_ne!(open, closed, "mittags offen, es fehlt nur die Ware");
    sim.run_until(SimTime::at(2, 1, 0), true);
    assert_eq!(answer(&mut sim, table, "food.eat_out"), closed);
}

/// Objekt des Typs `type_id` im Raum `key`.
fn object_with(sim: &SimWorld, key: &str, type_id: &str) -> ObjectId {
    let world = sim.world();
    let place = world.resource::<PlaceIndex>().place_id(key).unwrap();
    let mut objects = world.resource::<ObjectIndex>().0.values();
    let found = objects.find_map(|&e| {
        let o = world.get::<SmartObject>(e)?;
        (o.place == place && o.type_id == type_id).then_some(o.id)
    });
    found.unwrap_or_else(|| panic!("kein `{type_id}` in `{key}`"))
}

/// Eingangsreihenfolge im selben Tick, auch im Tick des Endes: Was dort endet,
/// ist fertig, der Abbruch findet nichts, die neue Wahl gilt.
#[test]
fn reihenfolge_im_tick() {
    use PlayerEventKind::{Aborted, Finished, Started};
    let (mut sim, _) = at_noon();
    let faucet = obj("a_flat_2_faucet");
    start(&mut sim, faucet, "faucet.drink");
    let now = sim.now();
    abort_at(&mut sim, now);
    choose(&mut sim, now, faucet, "faucet.wash_hands");
    sim.step();
    let got = kinds(&mut sim);
    let [Aborted(AbortReason::PlayerAborted), Started { ends_at }] = got[..] else {
        panic!("{got:?}");
    };

    abort_at(&mut sim, ends_at);
    choose(&mut sim, ends_at, faucet, "faucet.drink");
    sim.run_until(ends_at + 1, true);
    let got = kinds(&mut sim);
    assert!(matches!(got[..], [Finished, Started { .. }]), "{got:?}");

    // Umgekehrt: erst wählen, dann abbrechen beendet die neue Wahl.
    let now = sim.now();
    abort_at(&mut sim, now);
    choose(&mut sim, now, faucet, "faucet.drink");
    abort_at(&mut sim, now);
    sim.step();
    let got = kinds(&mut sim);
    assert!(
        matches!(got[..], [Aborted(_), Started { .. }, Aborted(_)]),
        "{got:?}"
    );
}

fn report_defect(sim: &mut SimWorld, object: ObjectId) {
    sim.push_intent(sim.now(), Intent::ReportDefect { object })
        .unwrap();
}

/// Gemeldet wird nur ein offener Mangel der eigenen Wohnung und nur einmal, auch von
/// unterwegs. Die Meldung nennt ihn, seinen Haushalt und die Frist des Vermieters.
#[test]
fn mangel_melden() {
    use PlayerEventKind::{DefectReported, ReportRejected};
    let (mut sim, player) = at_noon();
    stand_in(&mut sim, "main_street");
    sim.step();
    sim.run_until(sim.now() + 60, true);
    let (radiator, faucet) = (obj("a_flat_2_radiator"), obj("a_flat_2_faucet"));
    let other = obj("a_flat_1_faucet");
    for object in [radiator, other] {
        assert!(sim.fail_object_for_test(object));
    }
    let now = sim.now();
    let last = |sim: &SimWorld| sim.world().get::<PlayerActivity>(player).unwrap().last;
    assert!(last(&sim) < now, "seit der Pose keine Eingabe");
    let hash = sim.state_hash();
    for object in [faucet, ObjectId(77), other, radiator, radiator] {
        report_defect(&mut sim, object);
    }
    sim.step();
    assert_ne!(sim.state_hash(), hash);

    let defect = sim.defects().open_at(radiator).unwrap();
    let policies = sim.world().resource::<OwnerPolicies>();
    let reaction = policies.of(defect.owner.as_ref().unwrap()).reaction;
    let deadline = Some(ceil_to_grid(now + reaction.unwrap()));
    let filed = DefectReport {
        reported_at: now,
        reporter: sim.player().unwrap(),
        household: sim.player_household(),
        deadline,
    };
    assert_eq!(defect.report, Some(filed));
    let counted: u64 = sim.defects().counters.reports.values().sum();
    let by_others = sim.defects().open_at(other).unwrap().report.is_some();
    assert_eq!(counted, 1 + u64::from(by_others));
    let mine = &sim.player_defects()[..];
    assert!(
        matches!(mine, [d] if (d.reported_at, d.deadline) == (Some(now), deadline)),
        "{mine:?}"
    );
    let events = sim.drain_player_events();
    let got: Vec<_> = events.iter().map(|e| (e.at, e.object, &e.kind)).collect();
    assert_eq!(
        got,
        [
            (now, faucet, &ReportRejected(ReportError::NoDefect)),
            (now, ObjectId(77), &ReportRejected(ReportError::NoDefect)),
            (now, other, &ReportRejected(ReportError::NotYourHome)),
            (now, radiator, &DefectReported { deadline }),
            (now, radiator, &ReportRejected(ReportError::AlreadyReported)),
        ]
    );
    assert!(events.iter().all(|e| e.interaction.is_empty()));
    assert_eq!(last(&sim), now, "Melden zählt als Eingabe");
    assert_eq!(sim.inputs().pending_choices, []);
}

/// Zur Wohnung gehört auch das Bad. Ist ein Mangel behoben und dasselbe Objekt fällt
/// wieder aus, ist das ein neuer Mangel mit eigener Nachricht und Meldung.
#[test]
fn neuer_mangel_im_bad() {
    let (mut sim, _) = at_noon();
    let toilet = obj("a_flat_2_toilet");
    let mut defects = Vec::new();
    for _ in 0..2 {
        assert!(sim.fail_object_for_test(toilet));
        report_defect(&mut sim, toilet);
        sim.step();
        let got = kinds(&mut sim);
        assert!(
            matches!(got[..], [PlayerEventKind::DefectReported { .. }]),
            "{got:?}"
        );
        let mine = sim.player_defects();
        assert!(
            matches!(&mine[..], [d] if d.reported_at.is_some()),
            "{mine:?}"
        );
        defects.push(sim.defects().open_at(toilet).unwrap().id);
        assert!(sim.set_object_flag(toilet, "broken", false));
    }
    assert_ne!(defects[0], defects[1]);
    assert_eq!(sim.player_messages().len(), 2);
}

/// Wer im Bett liegt, schläft beim Melden weiter.
#[test]
fn melden_unterbricht_nichts() {
    let (mut sim, _) = at_noon();
    start(&mut sim, obj("a_flat_2_bed"), "bed.sleep");
    let task = sim.player_task();
    let radiator = obj("a_flat_2_radiator");
    assert!(sim.fail_object_for_test(radiator));
    report_defect(&mut sim, radiator);
    sim.step();
    let got = kinds(&mut sim);
    assert!(
        matches!(got[..], [PlayerEventKind::DefectReported { .. }]),
        "{got:?}"
    );
    assert_eq!(sim.player_task(), task);
}

/// Den Raum verlassen bricht ab, sich darin bewegen nicht.
#[test]
fn weggehen_bricht_ab() {
    let (mut sim, player) = at_noon();
    stand_in(&mut sim, "a_flat_2_room");
    start(&mut sim, obj("a_flat_2_bed"), "bed.sleep");
    let eye = sim.inputs().player_pose.unwrap().position;
    pose(&mut sim, Vec3::new(eye.x + 1.0, eye.y, eye.z));
    sim.step();
    assert_eq!(kinds(&mut sim), []);
    assert!(sim.world().get::<CurrentTask>(player).is_some());
    stand_in(&mut sim, "a_stairs_0");
    sim.step();
    assert_eq!(
        kinds(&mut sim),
        [PlayerEventKind::Aborted(AbortReason::PlayerAborted)]
    );
    assert_eq!(slots_used(&sim, obj("a_flat_2_bed")), 0);
}

/// `player_options` sagt vorher, was eine Wahl ergäbe, und lässt aus, was es für
/// Spieler nicht gibt.
#[test]
fn auswahl_sagt_antwort_voraus() {
    let (mut sim, _) = at_noon();
    let mut free = 0;
    let mut blocked = 0;
    let keys = ["bed", "stove", "fridge", "faucet", "radiator", "toilet"];
    for key in keys {
        let object = obj(&format!("a_flat_2_{key}"));
        for option in sim.player_options(object) {
            assert!(!option.interaction.starts_with("repair."));
            let got = answer(&mut sim, object, &option.interaction);
            match option.blocked {
                None => {
                    free += 1;
                    assert!(matches!(got, PlayerEventKind::Started { .. }), "{got:?}");
                    let now = sim.now();
                    abort_at(&mut sim, now);
                    sim.step();
                    kinds(&mut sim);
                }
                Some(reason) => {
                    blocked += 1;
                    assert_eq!(got, PlayerEventKind::Rejected(reason));
                }
            }
        }
    }
    assert!(free >= 4 && blocked >= 2, "{free} frei, {blocked} gesperrt");
    assert_eq!(sim.player_options(ObjectId(1)), []);
}

/// Die Antworten sind Anzeige, kein Zustand.
#[test]
fn antworten_nicht_im_hash() {
    let (mut sim, _) = at_noon();
    choose(&mut sim, NOON, obj("a_flat_2_bed"), "bed.sleep");
    sim.step();
    let before = sim.state_hash();
    assert_eq!(sim.drain_player_events().len(), 1);
    assert_eq!(sim.state_hash(), before);
}

fn place_of_player(sim: &SimWorld) -> city_core::PlaceId {
    let entity = sim.world().resource::<AgentIndex>().0[&sim.player().unwrap()];
    place_of(sim.world(), entity).unwrap()
}

/// Ohne Abnehmer fällt das Älteste heraus.
#[test]
fn antworten_sind_begrenzt() {
    let mut events = PlayerEvents::default();
    for tick in 0..EVENT_CAPACITY as u64 + 44 {
        events.push(PlayerEvent {
            at: SimTime(tick),
            object: ObjectId(1),
            interaction: "sit".into(),
            kind: PlayerEventKind::Finished,
        });
    }
    assert_eq!(events.0.len(), EVENT_CAPACITY);
    assert_eq!(events.0[0].at, SimTime(44));
}
