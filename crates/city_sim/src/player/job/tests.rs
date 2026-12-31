//! Die Stelle in der Bäckerei von `mini`, meist von Hand. Mit Autopilot und Kundschaft über
//! mehrere Tage: `city_headless/tests/stelle.rs`.

use super::*;
use crate::ai::{Location, begin_candidate_for_test};
use crate::business::{BusinessSchedule, Businesses};
use crate::day_plan::BlockKind;
use crate::economy::{BookingPurpose, Bookings, Ledger, Party};
use crate::execution::{AbortReason, TaskEvent, TaskEventKind};
use crate::maintenance::{UnitIndex, units_with_reporter};
use crate::objects::InteractionError::{NoSuchJob, NotHiring, RoomInaccessible};
use crate::player::tests::{START, registry, stand_in};
use crate::player::{HaltReason, Message};
use crate::population::object_id;
use crate::status::SickLeave;
use city_content::PlayerStartDef;
use city_core::{Intent, LapseGoal, TimeScale};
use proptest::prelude::*;

const COUNTER: &str = "bakery_counter_1";
const APPLY: &str = "job.apply";
const QUIT: &str = "job.quit";
const HOUR: u64 = SimTime::TICKS_PER_HOUR;
const MINUTE: u64 = SimTime::TICKS_PER_MINUTE;
const SHIFT: u64 = 6 * HOUR;
/// Ein Dienstag.
const DAY: u64 = 8;

struct Baker {
    sim: SimWorld,
    id: AgentId,
    entity: Entity,
}

/// Zieht um `at` ein, mit oder ohne Stelle, und bleibt in seiner Wohnung.
fn baker(at: SimTime, employed: bool) -> Baker {
    let registry = registry();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    let start = PlayerStartDef {
        job: employed.then(|| "bakery".to_owned()),
        ..START
    };
    let id = sim
        .run_to_entry(&registry, "mini", &start, at, |_| {})
        .unwrap();
    Baker {
        entity: sim.world().resource::<AgentIndex>().0[&id],
        sim,
        id,
    }
}

impl Baker {
    /// Steht ab `at` in `room`.
    fn stand(&mut self, at: SimTime, room: &str) {
        self.sim.run_until(at, true);
        stand_in(&mut self.sim, room);
    }

    fn until(&mut self, at: SimTime) {
        self.sim.run_until(at, true);
    }

    fn send(&mut self, intent: Intent) {
        self.sim.push_intent(self.sim.now(), intent).unwrap();
    }

    fn choose(&mut self, interaction: &str) {
        self.send(Intent::ChooseInteraction {
            object: object_id("mini", COUNTER),
            interaction: interaction.into(),
        });
    }

    /// Wählt an der Theke, sobald davor niemand bezahlt, und wartet das Ende ab.
    fn at_counter(&mut self, interaction: &str) {
        let taken = |e: &InteractionError| {
            matches!(
                e,
                InteractionError::SlotOccupied { .. } | InteractionError::SlotReserved { .. }
            )
        };
        for _ in 0..HOUR {
            match self.blocked(interaction) {
                Some(Some(e)) if taken(&e) => self.sim.step(),
                Some(None) => break,
                other => panic!("{interaction}: {other:?}"),
            }
        }
        self.choose(interaction);
        self.sim.run_until(self.sim.now() + 3 * MINUTE, true);
    }

    /// `None`: Es steht nicht im Angebot der Theke.
    fn blocked(&self, interaction: &str) -> Option<Option<InteractionError>> {
        let options = self.sim.player_options(object_id("mini", COUNTER));
        let found = options.into_iter().find(|o| o.interaction == interaction);
        found.map(|o| o.blocked)
    }

    fn kinds(&mut self) -> Vec<PlayerEventKind> {
        let events = self.sim.drain_player_events();
        events.into_iter().map(|e| e.kind).collect()
    }

    fn messages(&self) -> Vec<MessageKind> {
        let mailbox = self.sim.world().resource::<mailbox::Mailbox>();
        let kinds = mailbox.messages.iter().map(|m: &Message| m.kind.clone());
        let of_job = |k: &MessageKind| {
            matches!(
                k,
                MessageKind::Hired { .. }
                    | MessageKind::Wage { .. }
                    | MessageKind::Warning { .. }
                    | MessageKind::Dismissal { .. }
            )
        };
        kinds.filter(of_job).collect()
    }

    fn record(&self) -> Record {
        let job = self.sim.world().get::<Employment>(self.entity).unwrap();
        job.records[&bakery()]
    }

    fn employed(&self) -> bool {
        has_post(self.sim.world(), self.entity)
    }

    fn is_staff(&self) -> bool {
        let world = self.sim.world();
        let shop = world.resource::<PlaceIndex>().place_id("bakehouse");
        let by_rule = crate::ai::agent_is_staff_at(world, self.entity, shop.unwrap());
        let access = crate::ai::agent_access(world, self.entity);
        assert_eq!(access.staff_places.contains("bakery"), by_rule);
        by_rule
    }

    fn is_on_leave(&mut self, day: u64) {
        let mut leave = SickLeave::default();
        leave.days.insert(day);
        self.sim.world_mut().entity_mut(self.entity).insert(leave);
    }

    fn assert_conserved(&self) {
        let ledger = self.sim.world().resource::<Ledger>();
        assert_eq!(ledger.conservation_gap(), Money::ZERO);
    }
}

fn bakery() -> AccountId {
    AccountId::business("mini", "bakery")
}

fn at(day: u64, h: u64, m: u64) -> SimTime {
    SimTime::at(day, h, m)
}

/// Bewerben geht an der Theke, wenn geöffnet ist. Die erste Schicht ist am nächsten
/// Arbeitstag; heute ändert sich nichts.
#[test]
fn bewerben() {
    // Freitag: Der nächste Arbeitstag ist Montag.
    for (day, first) in [(DAY, DAY + 1), (11, 14)] {
        let mut b = baker(at(day, 6, 0), false);
        assert_eq!(b.sim.player_job(), None);
        b.stand(at(day, 6, 50), "bakery_shop");
        b.sim.step();
        assert_eq!(b.blocked(APPLY), Some(Some(RoomInaccessible)));
        assert_eq!(b.blocked(QUIT), None);
        b.until(at(day, 7, 30));
        b.kinds();
        b.at_counter(APPLY);
        let hired = PlayerEventKind::Hired {
            first: at(first, 7, 0),
        };
        assert!(b.kinds().contains(&hired));
        let business = bakery();
        let first = at(first, 7, 0);
        assert_eq!(b.messages(), [MessageKind::Hired { business, first }]);
        assert_eq!(b.sim.player_job().unwrap().start, first);
        assert!(!b.is_staff(), "heute ist er noch Kunde");
        assert_eq!((b.blocked(APPLY), b.blocked(QUIT).is_some()), (None, true));
        // Eine Wahl an der Ansicht vorbei gilt auch nicht.
        b.choose(APPLY);
        b.sim.step();
        assert_eq!(b.kinds(), [PlayerEventKind::Rejected(NoSuchJob)]);
        b.until(at(day, 14, 0));
        assert_eq!(
            b.record(),
            Record::default(),
            "keine Schicht am Tag der Zusage"
        );
    }
}

/// Im Kiosk gibt es keine Stelle, und wer mittendrin abbricht, hat sich nicht beworben.
#[test]
fn nur_wo_es_eine_stelle_gibt() {
    let mut b = baker(at(DAY, 9, 0), false);
    stand_in(&mut b.sim, "bakery_shop");
    b.sim.step();
    while b.blocked(APPLY) != Some(None) {
        b.sim.step();
    }
    b.choose(APPLY);
    b.sim.step();
    assert!(b.sim.player_task().is_some());
    b.send(Intent::AbortInteraction);
    b.until(at(DAY, 10, 0));
    assert!(!b.employed() && b.messages().is_empty());

    let kiosk = object_id("mini", "kiosk_counter_1");
    let options = b.sim.player_options(kiosk);
    assert!(options.iter().all(|o| !o.interaction.starts_with("job.")));
}

/// Personalrechte gelten von 06:00 bis 13:00, nur werktags und nicht an einem
/// Krankheitstag; von Hand wie im Autopilot.
#[test]
fn rechte_nur_um_die_schicht() {
    for autopilot in [false, true] {
        let mut b = baker(at(DAY, 5, 0), true);
        if autopilot {
            b.send(Intent::SetAutopilot(true));
        } else {
            // Bleibt da, sonst verlöre er sie vor dem Montag.
            stand_in(&mut b.sim, "bakery_shop");
        }
        for (time, expected) in [
            (at(DAY, 6, 0).ticks() - 1, false),
            (at(DAY, 6, 0).ticks(), true),
            (at(DAY, 13, 0).ticks() - 1, true),
            (at(DAY, 13, 0).ticks(), false),
            // Samstag öffnet die Bäckerei ohne ihn.
            (at(12, 9, 0).ticks(), false),
            (at(14, 9, 0).ticks(), true),
        ] {
            b.until(SimTime(time));
            assert_eq!(b.is_staff(), expected, "{autopilot} {}", SimTime(time));
            assert_eq!(by_hand(b.sim.world(), b.entity), !autopilot);
        }
        b.is_on_leave(14);
        assert!(!b.is_staff());
    }
}

/// Vor der Öffnung darf er an die Theke, aber nichts aus der Auslage nehmen. An ihr ist er
/// auch in der Schicht Kunde: Mit unbezahlter Ware hat er kein Personalrecht.
#[test]
fn als_kunde_kein_personalplatz() {
    let mut b = baker(at(DAY, 6, 0), true);
    b.stand(at(DAY, 6, 30), "bakery_shop");
    b.sim.step();
    let counter = |b: &Baker| b.sim.player_options(object_id("mini", COUNTER));
    let ids = |b: &Baker| -> Vec<(String, bool)> {
        let options = counter(b).into_iter();
        options.map(|o| (o.interaction, o.serves)).collect()
    };
    let working = [("checkout.pay".to_owned(), true), (QUIT.to_owned(), false)];
    assert_eq!(ids(&b), working);
    assert_eq!(b.blocked(QUIT), Some(Some(RoomInaccessible)));
    let display = object_id("mini", "bakery_display_1");
    let shelf = b.sim.player_options(display);
    assert!(!shelf.is_empty());
    assert!(shelf.iter().all(|o| o.blocked == Some(RoomInaccessible)));

    b.until(at(DAY, 7, 10));
    b.sim.step();
    let takes = |b: &Baker| {
        let options = b.sim.player_options(display).into_iter();
        options
            .filter(|o| o.blocked.is_none())
            .map(|o| o.interaction)
            .next()
    };
    let take = (0..HOUR)
        .find_map(|_| {
            takes(&b).or_else(|| {
                b.sim.step();
                None
            })
        })
        .expect("Ware in der Auslage");
    b.send(Intent::ChooseInteraction {
        object: display,
        interaction: take,
    });
    for _ in 0..5 * MINUTE {
        if shop::carries_unpaid(b.sim.world(), b.id) {
            break;
        }
        b.sim.step();
    }
    assert!(shop::carries_unpaid(b.sim.world(), b.id));
    assert!(!b.is_staff());
    assert!(counter(&b).iter().all(|o| !o.serves), "er bezahlt selbst");
}

/// Eine ganze Schicht gibt 53 €, eine krumme Zeit ihren Anteil, je Schicht auf den Cent
/// gerundet. Überwiesen wird montags um 08:00 vom Konto der Bäckerei.
#[test]
fn lohn_auf_den_cent() {
    let mut b = baker(at(DAY, 6, 0), true);
    b.stand(at(DAY, 6, 55), "bakery_staff_room");
    b.until(at(DAY, 13, 0));
    assert_eq!(
        b.record().owed,
        Money::ZERO,
        "das Ende ist noch nicht gerechnet"
    );
    b.sim.step();
    assert_eq!(b.record().owed, Money(5_300));

    // Mittwoch kommt er 7 Ticks zu spät und geht nach 4 h 11 min und 13 Ticks.
    let come = at(DAY + 1, 7, 0) + 7;
    stand_in(&mut b.sim, "sidewalk_d");
    b.stand(come, "bakery_shop");
    let worked = 4 * HOUR + 11 * MINUTE + 13;
    b.stand(come + worked, "sidewalk_d");
    b.kinds();
    b.until(at(DAY + 1, 13, 1));
    let expected = Money(5_300).fraction(worked as i64, SHIFT as i64);
    assert_eq!(expected, Money(3_697));
    let ended = PlayerEventKind::ShiftEnded {
        worked,
        pay: expected,
        bonus: Money::ZERO,
    };
    assert!(b.kinds().contains(&ended));
    let owed = Money(5_300) + expected;
    assert_eq!(b.record().owed, owed);

    // Donnerstag und Freitag fehlt er. Am Montag liegt die laufende Schicht noch nicht bei.
    b.until(at(14, 8, 0));
    let account = AccountId::Household(b.sim.player_household().unwrap());
    let balance = |b: &Baker| {
        b.sim
            .world()
            .resource::<Ledger>()
            .balance(&account)
            .unwrap()
    };
    assert_eq!(b.record().owed, owed);
    b.sim.step();
    assert_eq!(b.record().owed, Money::ZERO);
    let wages: Vec<(Party, Money, SimTime)> = {
        let bookings = b.sim.world().resource::<Bookings>();
        let own = bookings
            .iter()
            .filter(|x| x.purpose == BookingPurpose::Wage(b.id));
        own.map(|x| (x.from.clone(), x.amount, x.at)).collect()
    };
    assert_eq!(wages, [(Party::Account(bakery()), owed, at(14, 8, 0))]);
    let wage = MessageKind::Wage {
        business: bakery(),
        amount: owed,
    };
    assert!(b.messages().contains(&wage));
    assert!(balance(&b).is_positive());
    b.assert_conserved();
}

/// Genau die Hälfte reicht, ein Tick weniger nicht. Bezahlt wird beides.
#[test]
fn halbe_schicht_reicht() {
    for (worked, warnings) in [(SHIFT / 2, 0), (SHIFT / 2 - 1, 1)] {
        let mut b = baker(at(DAY, 6, 0), true);
        b.stand(at(DAY, 7, 0), "bakery_shop");
        b.stand(at(DAY, 7, 0) + worked, "sidewalk_d");
        b.until(at(DAY, 13, 1));
        assert_eq!(b.record().warnings, warnings, "{worked}");
        assert_eq!(b.record().owed, Money(2_650), "{worked}");
        assert_eq!(b.messages().len(), usize::from(warnings), "{worked}");
    }
}

/// Zwei Verwarnungen, mit der dritten Fehlschicht ist die Stelle weg, und sieben Tage lang
/// nimmt ihn der Betrieb nicht. Ein Krankheitstag dazwischen zählt nicht.
#[test]
fn drei_fehlschichten() {
    let mut b = baker(at(DAY, 6, 0), true);
    b.is_on_leave(DAY + 1);
    let warning = |count| MessageKind::Warning {
        business: bakery(),
        count,
        limit: 3,
    };
    b.until(at(DAY, 13, 1));
    assert_eq!(b.messages(), [warning(1)]);
    b.kinds();
    b.until(at(DAY + 1, 14, 0));
    assert_eq!(b.kinds(), [PlayerEventKind::ShiftSick]);
    assert_eq!(b.messages(), [warning(1)], "krankgemeldet");
    b.until(at(DAY + 2, 14, 0));
    assert_eq!(b.messages(), [warning(1), warning(2)]);
    assert!(b.employed());
    b.until(at(DAY + 3, 14, 0));
    let rehire_at = at(DAY + 10, 0, 0);
    let dismissal = MessageKind::Dismissal {
        business: bakery(),
        rehire_at,
    };
    assert_eq!(b.messages(), [warning(1), warning(2), dismissal]);
    assert!(!b.employed());
    assert_eq!(b.sim.player_job(), None);
    let world = b.sim.world();
    assert!(world.get::<Role>(b.entity).is_none() && world.get::<DayPlans>(b.entity).is_none());

    // Am Tag vor Ende der Frist noch nicht, am nächsten gleich zur Öffnung.
    b.stand(at(DAY + 9, 9, 0), "bakery_shop");
    b.sim.step();
    assert_eq!(b.blocked(APPLY), Some(Some(NotHiring { until: rehire_at })));
    b.choose(APPLY);
    b.sim.step();
    assert!(!b.employed());
    // Danach beginnt er wieder ohne Verwarnung.
    b.until(at(DAY + 10, 7, 0));
    b.sim.step();
    b.at_counter(APPLY);
    assert!(b.sim.now() < at(DAY + 10, 8, 0), "{}", b.sim.now());
    assert!(b.employed());
    assert_eq!(b.record(), Record::default());
    b.assert_conserved();
}

/// Kündigen rechnet die angebrochene Schicht ab und gibt keine Verwarnung. Der Lohn kommt
/// am Montag trotzdem.
#[test]
fn kuendigen() {
    let mut b = baker(at(DAY, 6, 0), true);
    b.stand(at(DAY, 7, 0), "bakery_shop");
    b.until(at(DAY, 8, 0));
    b.kinds();
    b.at_counter(QUIT);
    assert!(b.kinds().contains(&PlayerEventKind::Quit));
    assert!(!b.employed() && !b.is_staff());
    let owed = b.record().owed;
    assert!(owed > Money(880) && owed < Money(1_800), "{owed}");
    assert_eq!(b.record().warnings, 0);
    assert!(b.blocked(APPLY).is_some() && b.blocked(QUIT).is_none());
    b.until(at(14, 8, 1));
    assert_eq!(b.record().owed, Money::ZERO);
    assert_eq!(b.messages().len(), 1);
    b.assert_conserved();
}

/// Kurz vor Schichtende kommen, kündigen und sich neu bewerben umgeht die Verwarnung nicht,
/// und beim dritten Mal auch die Sperrfrist nicht.
#[test]
fn kuendigen_erspart_keine_verwarnung() {
    let mut b = baker(at(DAY, 6, 0), true);
    for count in 1..=3 {
        let day = DAY + u64::from(count) - 1;
        b.stand(at(day, 12, 50), "bakery_shop");
        b.sim.step();
        b.at_counter(QUIT);
        assert!(b.sim.now() < at(day, 13, 0) && !b.employed());
        let business = bakery();
        let last = b.messages().pop().unwrap();
        if count == 3 {
            let rehire_at = at(day + 7, 0, 0);
            assert_eq!(
                last,
                MessageKind::Dismissal {
                    business,
                    rehire_at
                }
            );
            let until = rehire_at;
            assert_eq!(b.blocked(APPLY), Some(Some(NotHiring { until })));
            assert_eq!(b.record().warnings, 0);
            break;
        }
        let limit = 3;
        assert_eq!(
            last,
            MessageKind::Warning {
                business,
                count,
                limit
            }
        );
        b.at_counter(APPLY);
        assert!(b.employed());
        assert_eq!(b.record().warnings, count);
        stand_in(&mut b.sim, "sidewalk_d");
    }
    // Ohne vergangene Schicht gibt es keine Verwarnung, hier am Samstag.
    let mut b = baker(at(12, 6, 0), true);
    b.stand(at(12, 9, 0), "bakery_shop");
    b.sim.step();
    b.at_counter(QUIT);
    assert_eq!((b.record().warnings, b.messages().len()), (0, 0));
}

/// Eine Verwarnung hält den Zeitraffer an, der Lohn nicht.
#[test]
fn zeitraffer_und_post_der_stelle() {
    let mut b = baker(at(DAY, 6, 0), true);
    b.until(at(DAY, 12, 0));
    let lapse = |b: &mut Baker, until: SimTime| {
        b.send(Intent::SetLapse(Some(LapseGoal { until: None })));
        b.send(Intent::SetAutopilot(true));
        b.send(Intent::SetTimeScale(TimeScale::X20));
        let _ = b.sim.run_until_halt(until, true);
    };
    lapse(&mut b, at(DAY, 14, 0));
    let halt = b.sim.last_halt().cloned().unwrap();
    let mailbox = b.sim.world().resource::<mailbox::Mailbox>();
    let warning = |m: &&Message| matches!(m.kind, MessageKind::Warning { .. });
    let id = mailbox.messages.iter().find(warning).unwrap().id;
    assert_eq!(halt.reason, HaltReason::Message { id });
    assert!(b.sim.now() <= at(DAY, 13, 0) + 1, "{}", b.sim.now());

    b.until(at(14, 7, 30));
    let end = at(14, 9, 0);
    lapse(&mut b, end);
    let wage = |m: &MessageKind| matches!(m, MessageKind::Wage { .. });
    assert!(b.messages().iter().any(wage));
    assert_eq!(b.sim.now(), end);
    assert!(b.sim.last_halt().is_none_or(|h| h.at < at(14, 7, 30)));
}

/// Voller Lauf und Ereignissprung sind gleich, auch wenn er mitten in der Schicht geht und
/// wiederkommt, fehlt und die Stelle verliert.
#[test]
fn sprung_wie_voller_lauf() {
    let run = |fast: bool| {
        let mut b = baker(at(DAY, 6, 0), true);
        let mut hashes = Vec::new();
        for (time, room) in [
            (at(DAY, 7, 0) + 11, "bakery_shop"),
            (at(DAY, 9, 13) + 5, "sidewalk_d"),
            (at(DAY, 12, 59) + 119, "bakery_shop"),
        ] {
            b.sim.run_until(time, fast);
            stand_in(&mut b.sim, room);
            hashes.push(b.sim.state_hash());
        }
        b.sim.run_until(at(DAY, 13, 0) + 1, fast);
        stand_in(&mut b.sim, "sidewalk_d");
        for time in [at(DAY, 20, 0), at(DAY + 1, 13, 0) + 1, at(DAY + 2, 14, 0)] {
            b.sim.run_until(time, fast);
            hashes.push(b.sim.state_hash());
        }
        (hashes, b.messages(), b.record())
    };
    let (full, fast) = (run(false), run(true));
    assert_eq!(full, fast);
    assert_eq!(full.1.len(), 3, "{:?}", full.1);
}

/// Jedes Feld der Stelle steht im Hash.
#[test]
fn stelle_im_hash() {
    let mut b = baker(at(DAY, 6, 0), true);
    b.stand(at(DAY, 6, 55), "bakery_shop");
    b.until(at(DAY, 8, 0));
    let job = b.sim.world().get::<Employment>(b.entity).unwrap().clone();
    let mut hash = |change: &dyn Fn(&mut Employment)| {
        let mut job = job.clone();
        change(&mut job);
        b.sim.world_mut().entity_mut(b.entity).insert(job);
        b.sim.state_hash()
    };
    fn shift(job: &mut Employment) -> &mut Shift {
        job.post.as_mut().unwrap().shift.as_mut().unwrap()
    }
    fn record(job: &mut Employment) -> &mut Record {
        job.records.get_mut(&bakery()).unwrap()
    }
    let kiosk = || AccountId::business("mini", "kiosk");
    let changes: [&dyn Fn(&mut Employment); 12] = [
        &|_| {},
        &|j| j.post = None,
        &|j| j.post.as_mut().unwrap().business = kiosk(),
        &|j| j.post.as_mut().unwrap().first_day += 1,
        &|j| j.post.as_mut().unwrap().shift = None,
        &|j| shift(j).start = shift(j).start + 1,
        &|j| shift(j).end = shift(j).end + 1,
        &|j| shift(j).since = None,
        &|j| shift(j).worked += 1,
        &|j| record(j).owed += Money(1),
        &|j| record(j).warnings += 1,
        &|j| record(j).rehire_at = Some(SimTime(1)),
    ];
    let hashes: std::collections::BTreeSet<u64> = changes.iter().map(|c| hash(c)).collect();
    assert_eq!(hashes.len(), changes.len());
}

/// Der Ereignissprung rechnet Beginn und Ende jeder Schicht. Heute fallen beide ohnehin auf
/// einen Takt, der immer gerechnet wird; darauf soll sich niemand verlassen.
#[test]
fn termine_fuer_den_sprung() {
    let mut b = baker(at(DAY, 6, 0), true);
    let mut due = |time: SimTime| {
        b.until(time);
        next_due(b.sim.world(), time)
    };
    assert_eq!(due(at(DAY, 6, 1)), Some(at(DAY, 7, 0)));
    assert_eq!(due(at(DAY, 7, 0) + 1), Some(at(DAY, 13, 0)));
    assert_eq!(due(at(DAY, 13, 0) + 1), Some(at(DAY + 1, 7, 0)));
    dismiss(b.sim.world_mut(), b.id, b.entity);
    assert_eq!(next_due(b.sim.world(), at(DAY, 14, 0)), None);
    // Am Freitag bewirbt er sich, montags geht es los.
    let mut b = baker(at(11, 6, 0), false);
    b.stand(at(11, 6, 50), "bakery_shop");
    b.until(at(11, 7, 30));
    b.at_counter(APPLY);
    let now = b.sim.now();
    assert_eq!(next_due(b.sim.world(), now), Some(at(14, 7, 0)));
}

/// Der Dienst an der Kasse beginnt ohne Recht aus dem Szenario und endet mit der Schicht,
/// ohne „geschlossen“.
#[test]
fn kasse_bis_zum_schichtende() {
    let mut b = baker(at(DAY, 6, 0), true);
    b.stand(at(DAY, 6, 55), "bakery_shop");
    b.sim.step();
    b.choose("checkout.pay");
    b.sim.step();
    assert!(b.sim.player_till().is_some(), "{:?}", b.kinds());
    let mut served = 0;
    let mut last = None;
    while b.sim.now() < at(DAY, 13, 0) {
        b.sim.step();
        let customer = b.sim.player_till().expect("im Dienst").customer;
        let since = customer.as_ref().map(|c| c.since);
        if customer.is_some_and(|c| c.active && b.sim.now() == c.since + 180) {
            b.send(Intent::CompleteInteraction {
                quality: 1.0,
                elapsed: 180,
            });
        }
        served += u32::from(since.is_some() && since != last);
        last = since.or(last);
    }
    assert!(served > 3, "{served} bedient");
    b.kinds();
    b.until(at(DAY, 13, 5));
    assert!(b.sim.player_till().is_none());
    assert!(
        b.sim
            .world()
            .get::<super::super::till::Till>(b.entity)
            .is_none()
    );
    let kinds = b.kinds();
    let rejected = |k: &PlayerEventKind| matches!(k, PlayerEventKind::Rejected(_));
    assert!(!kinds.iter().any(rejected), "{kinds:?}");
    // Immer das richtige Wechselgeld: der volle Bonus.
    let ended = PlayerEventKind::ShiftEnded {
        worked: SHIFT,
        pay: Money(5_830),
        bonus: Money(530),
    };
    assert!(kinds.contains(&ended), "{kinds:?}");
}

/// Der Betrieb rechnet nicht mit ihm: weder beim Personal noch beim Melden.
#[test]
fn betrieb_rechnet_nicht_mit_ihm() {
    let mut with = baker(at(DAY, 6, 0), true);
    let mut without = baker(at(DAY, 6, 0), false);
    let staff = |b: &Baker| {
        format!(
            "{:?}",
            b.sim.world().resource::<crate::goods::BusinessStaff>()
        )
    };
    let duty = |b: &Baker| {
        format!(
            "{:?}",
            b.sim.world().resource::<crate::business::Businesses>()
        )
    };
    for time in [at(DAY, 9, 0), at(DAY + 1, 6, 30), at(DAY + 1, 14, 0)] {
        with.until(time);
        without.until(time);
        assert_eq!(staff(&with), staff(&without), "{time}");
        assert_eq!(duty(&with), duty(&without), "{time}");
    }

    // Ohne Bäcker meldet dort niemand Defekte, auch er in der Schicht nicht.
    let mut b = baker(at(DAY, 6, 0), true);
    b.until(at(DAY, 9, 0));
    assert!(b.is_staff());
    let world = b.sim.world_mut();
    let shop = world.resource::<PlaceIndex>().place_id("bakery_shop");
    let unit = world.resource::<UnitIndex>().unit_of(shop.unwrap());
    let unit = unit.unwrap();
    assert!(units_with_reporter(world).contains(&unit));
    let others = world.resource::<AgentIndex>().0.values().copied();
    let others: Vec<Entity> = others.filter(|&e| e != b.entity).collect();
    for entity in others {
        world.entity_mut(entity).remove::<Role>();
    }
    assert!(!units_with_reporter(world).contains(&unit));
}

/// Der Zeitraffer hält eine Stunde vor der Schicht und, wenn er danach weiterläuft, zu
/// ihrem Beginn. Eine Verwarnung hält ihn auch an, der Lohn nicht.
#[test]
fn zeitraffer_haelt_zur_schicht() {
    let mut b = baker(at(DAY, 14, 0), true);
    let mut lapse = |until: SimTime| {
        b.send(Intent::SetLapse(Some(LapseGoal { until: None })));
        b.send(Intent::SetAutopilot(true));
        b.send(Intent::SetTimeScale(TimeScale::X20));
        let _ = b.sim.run_until_halt(until, true);
        let halt = b.sim.last_halt().cloned();
        halt.filter(|h| h.at == b.sim.now())
            .map(|h| (h.at, h.reason))
    };
    let start = at(DAY + 1, 7, 0);
    let shift = |halt: SimTime| Some((halt, HaltReason::Shift { start }));
    let tomorrow = at(DAY + 1, 12, 0);
    // Eine Stunde vorher, oder früher, wenn der Weg das braucht.
    let (halt, reason) = lapse(tomorrow).unwrap();
    assert_eq!(reason, HaltReason::Shift { start });
    assert!(
        halt <= at(DAY + 1, 6, 0) && halt > at(DAY + 1, 5, 40),
        "{halt}"
    );
    assert_eq!(lapse(tomorrow), shift(start));
    assert_eq!(lapse(tomorrow), None, "in der Schicht nicht noch einmal");
}

/// Im Autopilot plant er mit seiner Rolle, nach der Stelle wieder ohne.
#[test]
fn plan_im_autopilot() {
    let mut b = baker(at(DAY, 14, 0), true);
    b.send(Intent::SetAutopilot(true));
    let works = |b: &Baker, day: u64| {
        let plans = b.sim.world().get::<DayPlans>(b.entity).unwrap();
        plans
            .for_day(day)
            .is_some_and(|p| p.blocks.iter().any(|x| x.kind == BlockKind::Work))
    };
    b.until(at(DAY, 15, 0));
    assert!(works(&b, DAY + 1));
    b.until(at(DAY + 1, 12, 0));
    let world = b.sim.world();
    let here = world.get::<Location>(b.entity).unwrap().place;
    assert_eq!(
        world
            .resource::<PlaceIndex>()
            .meta(here)
            .unwrap()
            .unit_id
            .as_deref(),
        Some("bakery")
    );
    dismiss(b.sim.world_mut(), b.id, b.entity);
    assert!(!works(&b, DAY + 2));
    b.until(at(DAY + 2, 12, 0));
    assert!(!works(&b, DAY + 2) && !works(&b, DAY + 3));
}

/// Im Autopilot, untätig in `room` bis `left`. Der Laden schließt um `closes`, vor seiner
/// Schicht, wie an Tagen, an denen kein Bäcker bis 13:00 da ist: Den Schluss selbst erlebt er
/// also noch als Personal. Nur das Bedürfnis `need` steht tief.
fn vor_schichtende(room: &str, left: SimTime, closes: SimTime, need: Option<&str>) -> Baker {
    let mut b = baker(at(DAY, 5, 0), true);
    b.send(Intent::SetAutopilot(true));
    b.until(at(DAY, 12, 50));
    let world = b.sim.world();
    let room = world.resource::<PlaceIndex>().place_id(room);
    assert!(b.sim.park_agent_for_test(b.id, room.unwrap(), left));
    let now = b.sim.now();
    let mut businesses = b.sim.world_mut().resource_mut::<Businesses>();
    let state = businesses.by_account.get_mut(&bakery()).unwrap();
    let windows = &mut state.days.get_mut(&DAY).unwrap().windows;
    let last = windows.values_mut().filter_map(|w| w.last_mut());
    last.for_each(|w| w.window.closes = closes);
    let next = businesses.next_event_tick(now);
    b.sim.world_mut().resource_mut::<BusinessSchedule>().next = next;
    b.until(left);
    for other in ["hunger", "thirst", "energy", "bladder", "hygiene"] {
        let value = if need == Some(other) { 25.0 } else { 95.0 };
        assert!(b.sim.set_need_for_test(b.id, other, value));
    }
    b
}

/// Wer im Autopilot kurz vor Schichtende zur Theke losgeht, bedient dort danach nicht mehr,
/// sondern geht.
#[test]
fn ankunft_nach_schichtende() {
    let left = at(DAY, 12, 58) + MINUTE / 2;
    let mut b = vor_schichtende("bakery_staff_room", left, at(DAY, 12, 59), None);
    b.until(at(DAY, 13, 0));
    let task = b.sim.world().get::<crate::CurrentTask>(b.entity).unwrap();
    assert_eq!(task.task_id, "counter.serve");
    assert!(task.is_travelling());
    b.until(at(DAY, 13, 5));
    assert!(!is_there(b.sim.world(), b.entity));
}

/// Schließt der Laden vor seiner Schicht, geht er mit ihrem Ende: Was er im Personalraum
/// gerade tut oder vorhat, bricht ab wie sonst zum Ladenschluss, ohne Malus (Issue #252).
#[test]
fn schichtende_nach_ladenschluss() {
    let running = ("bakery_staff_room", at(DAY, 12, 59));
    let on_the_way = ("bakery_shop", at(DAY, 12, 59));
    for (need, task_id) in [("hunger", "staff.meal"), ("bladder", "toilet.use")] {
        for (room, left) in [running, on_the_way] {
            let case = format!("{task_id} aus {room}");
            let mut b = vor_schichtende(room, left, at(DAY, 12, 55), Some(need));
            begin_candidate_for_test(b.sim.world_mut(), b.id, task_id).expect(&case);
            b.until(at(DAY, 13, 0));
            let task = b.sim.world().get::<crate::CurrentTask>(b.entity).unwrap();
            assert_eq!(task.task_id, task_id, "{case}");
            assert_eq!(task.is_travelling(), room == on_the_way.0, "{case}");
            b.sim.drain_task_events();
            b.sim.step();
            let events = b.sim.drain_task_events();
            let closed = TaskEventKind::Aborted(AbortReason::ShopClosing);
            let aborted = |e: &TaskEvent| e.agent == b.id && e.kind == closed;
            assert!(events.iter().any(aborted), "{case}");
            b.until(at(DAY, 13, 4));
            assert!(!is_there(b.sim.world(), b.entity), "{case}");
        }
    }
}

impl Baker {
    /// Schaltet um und rechnet den Tick.
    fn autopilot(&mut self, on: bool) {
        self.send(Intent::SetAutopilot(on));
        self.sim.step();
        assert_eq!(self.sim.autopilot_since().is_some(), on);
    }

    /// Rechnet bis `end` und zählt, wie oft er sich seit dem letzten Aufruf auf den Weg machte,
    /// um sich zu bewerben.
    fn searches(&mut self, end: SimTime) -> usize {
        let mut count = 0;
        loop {
            // Stündlich: Der Puffer hält nur die letzten Ereignisse.
            for e in self.sim.drain_task_events() {
                let started = matches!(e.kind, crate::execution::TaskEventKind::Started { .. });
                if e.task_id == SEEK_TASK && started {
                    assert_eq!(e.agent, self.id);
                    count += 1;
                }
            }
            if self.sim.now() >= end {
                return count;
            }
            self.until((self.sim.now() + HOUR).min(end));
        }
    }

    /// Schreibt ihm einen Eintrag beim Betrieb, ohne Stelle.
    fn past(&mut self, rehire_at: Option<SimTime>) {
        let record = Record {
            rehire_at,
            ..Record::default()
        };
        let records = BTreeMap::from([(bakery(), record)]);
        let job = Employment {
            post: None,
            records,
        };
        self.sim.world_mut().entity_mut(self.entity).insert(job);
    }

    /// Rechnet Tick für Tick, bis er sich bewirbt: unterwegs oder schon an der Theke.
    fn until_seeking(&mut self, at_counter: bool) {
        let end = self.sim.now() + 3 * HOUR;
        loop {
            let task = self.sim.world().get::<crate::CurrentTask>(self.entity);
            let task = task.filter(|t| t.task_id == SEEK_TASK);
            if task.is_some_and(|t| t.is_travelling() != at_counter) {
                return;
            }
            assert!(self.sim.now() < end, "bewirbt sich nicht");
            self.sim.step();
        }
    }
}

/// Im Autopilot bewirbt er sich am ersten Vormittag, einmal und wie von Hand: dieselbe
/// Zusage, erste Schicht morgen. Dann hört er auf zu suchen und geht hin.
#[test]
fn autopilot_bewirbt_sich() {
    let mut b = baker(at(DAY, 5, 0), false);
    b.autopilot(true);
    assert_eq!(b.searches(at(DAY, 12, 0)), 1);
    let (business, first) = (bakery(), at(DAY + 1, 7, 0));
    assert_eq!(b.messages(), [MessageKind::Hired { business, first }]);
    assert_eq!(b.sim.player_job().unwrap().start, first);
    assert_eq!(b.searches(at(DAY + 1, 13, 1)), 0);
    assert_eq!(b.record().owed, Money(5_300));
    b.assert_conserved();
}

/// Nach Ladenschluss macht er sich nicht auf den Weg, am Morgen zur Öffnung schon.
#[test]
fn bewerbung_nur_wenn_geoeffnet() {
    let mut b = baker(at(DAY, 19, 0), false);
    b.autopilot(true);
    assert_eq!(b.searches(at(DAY + 1, 6, 30)), 0);
    assert_eq!(b.searches(at(DAY + 1, 12, 0)), 1);
    assert!(b.employed());
}

/// Von Hand bewirbt er sich nie von selbst, auch nicht im Laden.
#[test]
fn von_hand_sucht_er_nicht() {
    let mut b = baker(at(DAY, 6, 0), false);
    stand_in(&mut b.sim, "bakery_shop");
    assert_eq!(b.searches(at(DAY + 2, 0, 0)), 0);
    assert!(b.sim.world().get::<Employment>(b.entity).is_none());
}

/// Hat ihm der Betrieb gekündigt, fragt er dort erst nach der Sperrfrist wieder.
#[test]
fn autopilot_wartet_die_sperrfrist_ab() {
    let mut b = baker(at(DAY, 6, 0), false);
    let free = at(DAY + 2, 0, 0);
    b.past(Some(free));
    b.autopilot(true);
    assert_eq!(b.searches(SimTime(free.ticks() - 1)), 0);
    let shop = b.sim.world().resource::<PlaceIndex>();
    let shop = shop.place_id("bakery_shop").unwrap();
    assert!(!seeks_at(b.sim.world(), b.id, shop));
    b.until(free);
    assert!(seeks_at(b.sim.world(), b.id, shop));
    assert_eq!(b.searches(at(DAY + 2, 12, 0)), 1);
    assert!(b.employed());
}

/// Wer selbst gekündigt hat, will die Stelle nicht: Der Autopilot bewirbt sich dort nicht
/// mehr. Nimmt er sie von Hand wieder und verliert sie später, sucht er wie jeder andere.
#[test]
fn nach_eigener_kuendigung_sucht_er_nicht() {
    let mut b = baker(at(DAY, 6, 0), true);
    b.stand(at(DAY, 7, 0), "bakery_shop");
    b.until(at(DAY, 11, 0));
    b.at_counter(QUIT);
    assert!(!b.employed());
    b.autopilot(true);
    assert_eq!(b.searches(at(DAY + 3, 12, 0)), 0);
    assert!(!b.employed());

    b.autopilot(false);
    stand_in(&mut b.sim, "bakery_shop");
    b.sim.step();
    b.at_counter(APPLY);
    assert!(b.employed());
    b.past(Some(b.sim.now()));
    dismiss(b.sim.world_mut(), b.id, b.entity);
    b.autopilot(true);
    assert_eq!(b.searches(at(14, 12, 0)), 1);
    assert!(b.employed());
}

/// Schaltet er unterwegs aus, ist nichts passiert; an der Theke läuft die begonnene
/// Bewerbung zu Ende, wie jede Interaktion.
#[test]
fn umschalten_waehrend_der_bewerbung() {
    for at_counter in [false, true] {
        let mut b = baker(at(DAY, 7, 0), false);
        b.autopilot(true);
        b.until_seeking(at_counter);
        b.sim.drain_task_events();
        b.autopilot(false);
        assert_eq!(b.searches(at(DAY, 14, 0)), 0);
        assert_eq!(b.employed(), at_counter);
        assert_eq!(b.messages().len(), usize::from(at_counter));
    }
}

/// Kein Bewohner bewirbt sich, und selbst eine Bewerbung gäbe ihm nichts.
#[test]
fn bewohner_bewerben_sich_nicht() {
    let mut b = baker(at(DAY, 6, 0), false);
    let agents = b.sim.world().resource::<AgentIndex>().0.clone();
    for &id in agents.keys() {
        assert!(!seeks_work(b.sim.world(), id), "{id}");
    }
    b.autopilot(true);
    for &id in agents.keys() {
        assert_eq!(seeks_work(b.sim.world(), id), id == b.id, "{id}");
    }
    let (&id, &entity) = agents.iter().find(|&(&id, _)| id != b.id).unwrap();
    let apply = registry().interactions[APPLY].clone();
    let counter = object_id("mini", COUNTER);
    let counter = b.sim.world().resource::<crate::objects::ObjectIndex>().0[&counter];
    let role = b.sim.world().get::<Role>(entity).cloned();
    apply_effects(b.sim.world_mut(), id, entity, counter, &apply);
    assert!(b.sim.world().get::<Employment>(entity).is_none());
    assert_eq!(b.sim.world().get::<Role>(entity).cloned(), role);
    assert!(b.messages().is_empty());
}

/// Voller Lauf und Ereignissprung sind auch über Suche, Zusage und erste Schicht gleich.
#[test]
fn suche_im_sprung_wie_im_vollen_lauf() {
    let run = |fast: bool| {
        let mut b = baker(at(DAY, 5, 0), false);
        b.autopilot(true);
        let hours = (6..=33).map(|h| {
            b.sim.run_until(at(DAY, h, 0) + 7, fast);
            b.sim.state_hash()
        });
        (hours.collect::<Vec<_>>(), b.messages())
    };
    let (full, fast) = (run(false), run(true));
    assert_eq!(full, fast);
    assert_eq!(full.1.len(), 1);
}

/// In der Schicht zählt die Ansicht seine Zeit bis jetzt, davor und danach nichts.
#[test]
fn zeit_in_der_schicht() {
    let mut b = baker(at(DAY, 6, 0), true);
    let worked = |b: &Baker| b.sim.player_job().unwrap().worked;
    assert_eq!(worked(&b), None);
    b.stand(at(DAY, 7, 30), "bakery_shop");
    assert_eq!(worked(&b), Some(0));
    b.stand(at(DAY, 9, 0), "sidewalk_d");
    assert_eq!(worked(&b), Some(90 * MINUTE));
    b.until(at(DAY, 13, 0));
    assert_eq!(worked(&b), Some(90 * MINUTE));
    b.sim.step();
    assert_eq!(worked(&b), None);
}

/// Steht zum Schichtende noch jemand an der Kasse, bedient er ihn zu Ende, auch Stunden
/// später. Lohn gibt es nur für die Schicht, und danach ist der Dienst vorbei.
#[test]
fn schichtende_mitten_im_kunden() {
    let mut b = baker(at(DAY, 6, 0), true);
    b.stand(at(DAY, 6, 55), "bakery_shop");
    b.sim.step();
    b.choose("checkout.pay");
    b.until(at(DAY, 12, 0));
    let customer = |b: &Baker| b.sim.player_till().and_then(|t| t.customer);
    let first = customer(&b).expect("seit dem Morgen jemand an der Kasse");
    b.kinds();
    b.until(at(DAY, 15, 0));
    let still = customer(&b).unwrap();
    assert_eq!((still.agent, still.since), (first.agent, first.since));
    assert!(still.active);
    let ended = PlayerEventKind::ShiftEnded {
        worked: SHIFT,
        pay: Money(5_300),
        bonus: Money::ZERO,
    };
    assert_eq!(b.kinds().iter().filter(|&k| *k == ended).count(), 1);
    b.send(Intent::CompleteInteraction {
        quality: 1.0,
        elapsed: 180,
    });
    b.until(at(DAY, 15, 1));
    assert!(b.sim.player_till().is_none());
    let kinds = b.kinds();
    let bad = |k: &PlayerEventKind| {
        matches!(
            k,
            PlayerEventKind::Rejected(_) | PlayerEventKind::ShiftEnded { .. }
        )
    };
    assert!(!kinds.iter().any(bad), "{kinds:?}");
}

/// Steht zum Schichtbeginn an der Theke und kassiert. Die andere ist kaputt, damit alle zu
/// ihm kommen.
fn at_till() -> Baker {
    let mut b = baker(at(DAY, 6, 0), true);
    let other = object_id("mini", "bakery_counter_2");
    b.sim.set_object_flag(other, "broken", true);
    b.stand(at(DAY, 6, 55), "bakery_shop");
    b.until(at(DAY, 7, 0) + 1);
    b.choose("checkout.pay");
    b.sim.step();
    assert!(b.sim.player_till().is_some(), "{:?}", b.kinds());
    b
}

impl Baker {
    /// Bringt den nächsten Kunden nach `ticks` mit `quality` zu Ende, `None`: automatisch.
    fn serve(&mut self, quality: Option<f32>, ticks: u64) {
        let customer = |b: &Baker| b.sim.player_till().unwrap().customer;
        while !customer(self).is_some_and(|c| c.active) {
            assert!(self.sim.now() < at(DAY, 13, 0), "niemand kam");
            self.sim.step();
        }
        let since = customer(self).unwrap().since;
        self.until(since + ticks);
        let elapsed = ticks;
        self.send(match quality {
            Some(quality) => Intent::CompleteInteraction { quality, elapsed },
            None => Intent::AutomateInteraction,
        });
        while customer(self).is_some_and(|c| c.since == since) {
            self.sim.step();
        }
    }

    fn rating(&self) -> ShiftRating {
        self.sim.player_till().unwrap().shift.unwrap()
    }

    fn shift(&self) -> Shift {
        let post = post(self.sim.world(), self.entity).unwrap();
        post.shift.unwrap()
    }
}

/// Je Kunde zählt nur das Ergebnis: selbst kassiert mit seiner Qualität, automatisch 50 %,
/// und wie lange er braucht, ist gleich. Der Mittelwert macht den Bonus.
#[test]
fn bonus_aus_dem_mittelwert() {
    let mut b = at_till();
    let rating = |served, bonus_permille| ShiftRating {
        served,
        bonus_permille,
    };
    assert_eq!(b.rating(), rating(0, 0));
    b.serve(Some(1.0), 90);
    assert_eq!(b.rating(), rating(1, 100));
    b.serve(None, 10);
    assert_eq!(b.rating(), rating(2, 50));
    // Eine halbe Stunde für einen Kunden kostet nichts.
    b.serve(Some(1.0), 30 * MINUTE);
    assert_eq!(b.rating(), rating(3, 67));
    // Schlechter als automatisch geht nicht.
    b.serve(Some(0.1), 90);
    assert_eq!((b.shift().served, b.shift().quality), (4, 3_000));
    assert_eq!(b.rating(), rating(4, 50));
    // Wer mittendrin abbricht, hat niemanden bedient.
    while b.sim.player_till().unwrap().customer.is_none() {
        b.sim.step();
    }
    b.send(Intent::AbortInteraction);
    b.until(at(DAY, 13, 0));
    b.sim.step();
    assert_eq!(b.record().owed, Money(5_300 + 265));
    b.assert_conserved();
}

/// Überweist die Bäckerei am Montag mit dem Bonus, und die Geldmenge stimmt.
#[test]
fn bonus_kommt_mit_dem_lohn() {
    let mut b = at_till();
    b.serve(Some(1.0), 90);
    b.send(Intent::AbortInteraction);
    // Den Rest der Woche fehlt er zweimal, bezahlt wird trotzdem diese Schicht.
    b.until(at(DAY, 13, 1));
    stand_in(&mut b.sim, "sidewalk_d");
    b.until(at(14, 8, 1));
    let wages = b.messages();
    let paid =
        |k: &&MessageKind| matches!(k, MessageKind::Wage { amount, .. } if *amount == Money(5_830));
    assert_eq!(wages.iter().filter(paid).count(), 1, "{wages:?}");
    b.assert_conserved();
}

/// Erkältung und Erschöpfung drücken, was er selbst schafft, nie unter automatisch.
#[test]
fn status_senkt_die_qualitaet() {
    use crate::status::{StatusSource, end_status, set_status};
    for (effects, permille) in [
        (&["cold"][..], 700),
        (&["exhaustion"], 600),
        (&["cold", "exhaustion"], 500),
    ] {
        let mut b = at_till();
        let entity = b.entity;
        for id in effects {
            let from = StatusSource::Interaction(NO_OBJECT);
            // Unter der Schwelle zur Krankmeldung.
            set_status(b.sim.world_mut(), entity, id, 0.4, from);
        }
        b.serve(Some(1.0), 90);
        assert_eq!(b.shift().quality, permille, "{effects:?}");
        b.serve(None, 10);
        assert_eq!(b.shift().quality, permille + 500, "{effects:?}");
        for id in effects {
            end_status(b.sim.world_mut(), entity, id);
        }
        b.serve(Some(1.0), 90);
        assert_eq!(b.shift().quality, permille + 1_500, "{effects:?}");
    }
}

/// Kann die Kundin nicht bezahlen, zählt sie nicht, gleich wer von beiden zuerst abgerechnet
/// wird. Das hängt an den IDs; beides muss vorkommen.
#[test]
fn ohne_bezahlung_zaehlt_niemand() {
    let mut b = at_till();
    let mut orders = [0; 2];
    while orders.contains(&0) {
        while b.sim.player_till().unwrap().customer.is_none() {
            assert!(b.sim.now() < at(DAY, 13, 0), "{orders:?}");
            b.sim.step();
        }
        let customer = b.sim.player_till().unwrap().customer.unwrap();
        orders[usize::from(customer.agent < b.id)] += 1;
        // Leert ihr Konto erst, wenn sie schon an der Kasse steht.
        let world = b.sim.world();
        let payer = world.resource::<AgentIndex>().0[&customer.agent];
        let account = crate::economy::household_account(world, payer).unwrap();
        crate::test_support::drain_household(&mut b.sim, &account);
        let before = b.shift().served;
        b.serve(Some(1.0), 90);
        assert_eq!(b.shift().served, before);
    }
}

proptest! {
    /// Der Bonus liegt zwischen nichts und dem Höchsten, wächst mit der Qualität und hängt
    /// nicht daran, wie viele er bediente.
    #[test]
    fn bonus_in_grenzen(
        cents in 0i64..20_000,
        max in 0u8..=100,
        all in prop::collection::vec((prop::option::of(0u16..=1_000), 0u16..=1_000), 0..60),
        times in 2u32..5,
    ) {
        let pay = Money(cents);
        let sum: u64 = all.iter().map(|&(q, work)| u64::from(rated(q, work))).sum();
        let n = all.len() as u32;
        let got = bonus(pay, max, n, sum);
        prop_assert!(got >= Money::ZERO && got <= pay.percent(i64::from(max)));
        prop_assert_eq!(got, bonus(pay, max, n * times, sum * u64::from(times)));
        let best: Vec<_> = all.iter().map(|&(q, _)| u64::from(rated(q, 1_000))).collect();
        prop_assert!(bonus(pay, max, n, best.iter().sum()) >= got);
        prop_assert_eq!(bonus(pay, max, n, u64::from(n) * 500), Money::ZERO);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    /// Bei jeder Qualität und jeder Zeit: Die Bezahlung hält die Mindestdauer ein, die
    /// Qualität zählt wie gewertet, und gebucht ist derselbe Preis.
    #[test]
    fn jede_qualitaet_und_zeit(permille in 0u16..=1_000, ticks in 1u64..2_000) {
        let mut b = at_till();
        while b.sim.player_till().unwrap().customer.is_none() {
            b.sim.step();
        }
        let customer = b.sim.player_till().unwrap().customer.unwrap();
        b.sim.drain_task_events();
        b.serve(Some(f32::from(permille) / 1_000.0), ticks);
        prop_assert_eq!(b.shift().quality, u64::from(permille.max(500)));
        let events = b.sim.drain_task_events();
        let counter = object_id("mini", COUNTER);
        let paid = events.iter().find_map(|e| match &e.kind {
            TaskEventKind::GoodsPaid { goods, .. } if e.object_id == Some(counter) => {
                Some((e.at, goods.clone()))
            }
            _ => None,
        });
        let (ended, goods) = paid.unwrap();
        prop_assert!(ended >= customer.since + customer.ticks.0);
        prop_assert!(ended <= customer.since + ticks.max(customer.ticks.0) + 2);
        let expected: Vec<_> = customer.goods.iter().map(|(g, n, _)| (g.clone(), *n)).collect();
        prop_assert_eq!(goods, expected);
        b.assert_conserved();
    }
}
