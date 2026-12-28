//! Warten und Schlafen mit den Tasten des Spiels, im Viertel mit Spieler und Physik.

use super::*;
use crate::act::tests::{
    MORNING, begin, clock, note, pace, playing, record_path, replayed, sent, sleep_through,
    stand_at, task, town,
};
use crate::graybox::ViewCut;
use crate::intent_log::LogEntry;
use crate::locks::tests::{foot, game, now};
use crate::player::tests::{frames, key, tap};
use crate::walk_tests::registry;
use city_sim::object_id;
use city_sim::player::HaltReason;

const BED: &str = "a_flat_2_bed";
const FAUCET: &str = "a_flat_2_faucet";
const RADIATOR: &str = "a_flat_2_radiator";
const HOUR: u64 = SimTime::TICKS_PER_HOUR;
const MINUTE: u64 = SimTime::TICKS_PER_MINUTE;

fn sim(app: &App) -> &SimWorld {
    &app.world().resource::<Sim>().0
}

fn resting(app: &App) -> &Resting {
    app.world().resource()
}

fn panel(app: &App) -> Option<&Panel> {
    resting(app).panel.as_ref()
}

fn until(app: &App) -> Option<SimTime> {
    panel(app).expect("Kasten zu").until
}

fn line(app: &App) -> Option<&str> {
    resting(app).line.as_deref()
}

fn scale(app: &App) -> TimeScale {
    clock(app).scale
}

fn runs_lapse(app: &App) -> bool {
    sim(app).lapse().is_some()
}

fn need(app: &mut App, need: &str, value: f32) {
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    let player = sim.player().unwrap();
    assert!(sim.set_need_for_test(player, need, value));
}

/// Das Spiel ab `at`, alle Bedürfnisse voll.
fn rested(hz: f64, at: SimTime) -> App {
    let mut app = town(hz, at);
    let needs: Vec<_> = registry().needs.keys().cloned().collect();
    for id in needs {
        need(&mut app, &id, 100.0);
    }
    app
}

/// Gesendetes zu Tempo und Zeitraffer mit Tick, ab dem Eintrag `from`.
fn wishes(app: &App, from: usize) -> Vec<(SimTime, Intent)> {
    let entries = clock(app).log.entries[from..].iter();
    let own = entries.filter_map(|e| match e {
        LogEntry::Intent(at, i @ (Intent::SetTimeScale(_) | Intent::SetLapse(_))) => {
            Some((*at, i.clone()))
        }
        _ => None,
    });
    own.collect()
}

fn logged(app: &App) -> usize {
    clock(app).log.entries.len()
}

fn goal(until: Option<SimTime>) -> Intent {
    Intent::SetLapse(Some(LapseGoal { until }))
}

/// Rechnet, bis der Zeitraffer endet, und gibt den Grund zurück.
fn wait_for_end(app: &mut App) -> HaltReason {
    for _ in 0..20_000 {
        if !runs_lapse(app) {
            return sim(app).last_halt().unwrap().reason.clone();
        }
        app.update();
    }
    panic!("endet nicht");
}

/// Stellt ihn ans Bett und beginnt zu schlafen.
fn asleep(app: &mut App) {
    stand_at(app, BED);
    tap(app, KeyCode::KeyE);
    tap(app, KeyCode::KeyE);
    frames(app, 2);
    assert_eq!(task(app), Some(("bed.sleep", true)), "{}", note(app));
    assert!(runs_lapse(app));
}

/// `R` öffnet und schließt, Eingabe beginnt in einem Bild mit Tempo und Ziel für denselben
/// Tick. Er endet genau am Ziel, dort gilt 1×, und der Grund steht sechs Sekunden da.
#[test]
fn warten_bis_zur_uhrzeit() {
    for hz in [30.0, 60.0, 144.0] {
        for enter in [KeyCode::Enter, KeyCode::NumpadEnter] {
            let mut app = rested(hz, MORNING);
            let from = logged(&app);
            tap(&mut app, KeyCode::KeyR);
            assert_eq!(panel(&app).unwrap().what, What::Wait);
            tap(&mut app, KeyCode::KeyR);
            assert_eq!(panel(&app), None);
            tap(&mut app, KeyCode::KeyR);
            // Kurz nach 07:00 liegt 07:30 schon keine halbe Stunde mehr entfernt.
            let at = SimTime::at(0, 8, 0);
            assert_eq!(until(&app), Some(at));
            assert_eq!((scale(&app), line(&app)), (TimeScale::X1, None));
            assert_eq!(wishes(&app, from), [], "Öffnen sendet nichts");
            let before = now(&app);
            key(&mut app, enter, true);
            app.update();
            let begin = [
                (before, Intent::SetTimeScale(WAIT_SCALE)),
                (before, goal(Some(at))),
            ];
            assert_eq!(wishes(&app, from), begin);
            assert_eq!(now(&app), before + 1, "ein Tick, schon mit den Halteregeln");
            assert_eq!(sim(&app).lapse().unwrap().until, Some(at));
            assert_eq!(panel(&app), None);
            assert_eq!(line(&app), Some("Du wartest bis 08:00\n1 beendet"));
            key(&mut app, enter, false);
            assert_eq!(wait_for_end(&mut app), HaltReason::Time);
            assert_eq!((now(&app), scale(&app)), (at, TimeScale::X1));
            let ended = "08:00 – fertig gewartet";
            assert_eq!(line(&app), Some(ended));
            frames(&mut app, (5.9 * hz) as u32);
            assert_eq!(line(&app), Some(ended));
            frames(&mut app, (0.2 * hz) as u32 + 1);
            assert_eq!(line(&app), None);
            assert_eq!(wishes(&app, from).len(), 3, "nur noch das 1× des Halts");
        }
    }
}

/// Das erste `E` am Bett öffnet nur den Wecker, auch gehalten und zusammen mit einer
/// Gehtaste. Das zweite wählt den Schlaf, und sobald er läuft, beginnen 120× und Wecker.
/// Wohin er dabei sieht, zählt nicht.
#[test]
fn e_am_bett_stellt_den_wecker() {
    let mut app = rested(144.0, SimTime::at(0, 23, 10));
    stand_at(&mut app, BED);
    let from = logged(&app);
    key(&mut app, KeyCode::KeyE, true);
    frames(&mut app, 60);
    key(&mut app, KeyCode::KeyE, false);
    app.update();
    let object = object_id("mini", BED);
    let bed = What::Sleep {
        object,
        interaction: "bed.sleep".into(),
    };
    let at = SimTime::at(1, 7, 0);
    assert_eq!(panel(&app).unwrap().what, bed);
    assert_eq!(until(&app), Some(at));
    assert_eq!((sent(&app).len(), task(&app)), (0, None));
    app.world_mut().resource_mut::<Player>().yaw += 180.0;
    app.update();
    key(&mut app, KeyCode::KeyE, true);
    app.update();
    assert_eq!((sent(&app), panel(&app)), (vec!["bed.sleep"], None));
    assert_eq!(scale(&app), TimeScale::X1, "erst muss er schlafen");
    key(&mut app, KeyCode::KeyE, false);
    frames(&mut app, 10);
    assert_eq!(task(&app), Some(("bed.sleep", true)));
    let begun = wishes(&app, from);
    let (tick, _) = begun[0];
    let want = [
        (tick, Intent::SetTimeScale(SLEEP_SCALE)),
        (tick, goal(Some(at))),
    ];
    assert_eq!(begun, want);
    assert_eq!(line(&app), Some("Du schläfst bis 07:00\n1 beendet"));
    assert_eq!(wait_for_end(&mut app), HaltReason::Time);
    assert_eq!((now(&app), scale(&app)), (at, TimeScale::X1));
    assert_eq!(line(&app), Some("07:00 – dein Wecker"));
    frames(&mut app, 10);
    assert_eq!(task(&app), None, "aufgewacht");
    assert_eq!(sent(&app), ["bed.sleep"]);

    // Mit einer Gehtaste im selben Bild geschieht nichts, auch kein Schlaf ohne Wecker.
    stand_at(&mut app, BED);
    for code in [KeyCode::KeyE, KeyCode::KeyW] {
        key(&mut app, code, true);
    }
    app.update();
    for code in [KeyCode::KeyE, KeyCode::KeyW] {
        key(&mut app, code, false);
    }
    frames(&mut app, 5);
    assert_eq!((panel(&app), sent(&app).len()), (None, 1));
    // An einem anderen Möbel gehört `E` weiter dem Handeln, auch bei offenem Kasten.
    stand_at(&mut app, FAUCET);
    tap(&mut app, KeyCode::KeyR);
    begin(&mut app, "faucet.drink");
    assert_eq!(panel(&app).unwrap().what, What::Wait);
    tap(&mut app, KeyCode::KeyE);
    assert_eq!(sent(&app).len(), 2);
}

/// Eingabe schläft genauso, ein kaputtes Bett sagt seinen Grund, und eine Wahl, die die
/// Simulation ablehnt, beginnt keinen Zeitraffer.
#[test]
fn ohne_schlaf_kein_zeitraffer() {
    let mut app = rested(60.0, MORNING);
    stand_at(&mut app, BED);
    tap(&mut app, KeyCode::KeyE);
    tap(&mut app, KeyCode::Enter);
    frames(&mut app, 3);
    assert_eq!(scale(&app), SLEEP_SCALE);
    tap(&mut app, KeyCode::Digit1);
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 3);
    assert_eq!(task(&app), None);

    tap(&mut app, KeyCode::KeyE);
    assert!(panel(&app).is_some());
    let from = logged(&app);
    let bed = object_id("mini", BED);
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    assert!(sim.fail_object_for_test(bed));
    // Der Kasten kennt noch das heile Bett.
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 10);
    assert_eq!(note(&app), "Geht nicht: kaputt");
    assert_eq!((task(&app), scale(&app)), (None, TimeScale::X1));
    assert_eq!((wishes(&app, from).len(), &resting(&app).start), (0, &None));
    let count = sent(&app).len();
    tap(&mut app, KeyCode::KeyE);
    assert_eq!((panel(&app), sent(&app).len()), (None, count));
    assert_eq!(note(&app), "Geht nicht: kaputt");
}

/// Die Pfeile stellen halbe Stunden, vor der frühesten wartet er ohne Ziel, und gehalten
/// laufen sie weiter. Der Blick neigt sich solange nicht, dreht sich aber.
#[test]
fn pfeile_stellen_die_zeit() {
    let mut app = rested(100.0, SimTime::at(0, 9, 40));
    let view = |app: &App| {
        let player = app.world().resource::<Player>();
        (player.yaw, player.pitch)
    };
    let start = view(&app);
    tap(&mut app, KeyCode::KeyR);
    let at = |h, m| Some(SimTime::at(0, h, m));
    assert_eq!(until(&app), at(10, 30));
    for (code, want) in [
        (KeyCode::ArrowDown, None),
        (KeyCode::ArrowDown, None),
        (KeyCode::ArrowUp, at(10, 30)),
        (KeyCode::ArrowUp, at(11, 0)),
        (KeyCode::ArrowDown, at(10, 30)),
    ] {
        tap(&mut app, code);
        assert_eq!(until(&app), want);
    }
    // 0,4 s Pause, dann alle 0,1 s, bis höchstens einen Tag.
    key(&mut app, KeyCode::ArrowUp, true);
    frames(&mut app, 60);
    let held = until(&app);
    assert!(at(12, 0) <= held && held <= at(12, 30), "{held:?}");
    frames(&mut app, 600);
    key(&mut app, KeyCode::ArrowUp, false);
    app.update();
    assert_eq!(until(&app), Some(SimTime::at(1, 9, 30)));
    assert_eq!(view(&app), start);
    key(&mut app, KeyCode::ArrowLeft, true);
    frames(&mut app, 10);
    key(&mut app, KeyCode::ArrowLeft, false);
    assert!(view(&app).0 > start.0 + 5.0);
    tap(&mut app, KeyCode::KeyR);
    key(&mut app, KeyCode::ArrowUp, true);
    frames(&mut app, 10);
    assert!(view(&app).1 > start.1 + 5.0, "zu gilt die Taste dem Blick");
}

/// Der Wecker reicht höchstens acht Stunden, mindestens eine halbe, und beim Weiterschlafen
/// zählen die acht Stunden ab dem Einschlafen; vorgeschlagen ist der gestellte Wecker.
#[test]
fn grenzen_des_weckers() {
    let mut app = rested(60.0, SimTime::at(0, 20, 0));
    stand_at(&mut app, BED);
    tap(&mut app, KeyCode::KeyE);
    let latest = |app: &App| sim(app).latest_alarm("bed.sleep");
    let first = until(&app).unwrap();
    assert!(first <= latest(&app).unwrap() && first + MINUTE > SimTime::at(1, 4, 0));
    assert_eq!(
        panel(&app).unwrap().limit(sim(&app)),
        Some(latest(&app).unwrap() - now(&app))
    );
    for _ in 0..3 {
        tap(&mut app, KeyCode::ArrowUp);
        // Der Tick kann seit dem Druck weiter sein.
        assert!(latest(&app).unwrap() - until(&app).unwrap() <= 2);
    }
    for _ in 0..20 {
        tap(&mut app, KeyCode::ArrowDown);
    }
    assert_eq!(
        until(&app),
        Some(SimTime::at(0, 21, 0)),
        "ohne Ziel schläft niemand ein"
    );
    assert_eq!(panel(&app).unwrap().limit(sim(&app)), None);
    // Läuft die Zeit am Ziel vorbei, rückt es nach.
    let sim_mut = &mut app.world_mut().resource_mut::<Sim>().0;
    sim_mut.run_until(SimTime::at(0, 20, 40), true);
    app.update();
    assert_eq!(until(&app), Some(SimTime::at(0, 21, 30)));

    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 60);
    tap(&mut app, KeyCode::Digit1);
    assert_eq!(task(&app), Some(("bed.sleep", true)));
    let end = latest(&app).unwrap();
    assert!(end < now(&app) + (8 * HOUR - 20 * MINUTE));
    tap(&mut app, KeyCode::KeyR);
    let on = What::SleepOn {
        interaction: "bed.sleep".into(),
    };
    assert_eq!(panel(&app).unwrap().what, on);
    assert_eq!(until(&app), Some(SimTime::at(0, 21, 30)));
    for _ in 0..20 {
        tap(&mut app, KeyCode::ArrowUp);
    }
    assert_eq!(until(&app), Some(end), "vor 07:00 ist Schluss");
    assert_eq!(panel(&app).unwrap().limit(sim(&app)), Some(8 * HOUR));
    tap(&mut app, KeyCode::ArrowDown);
    let at = until(&app).unwrap();
    assert!(at < end && at.is_aligned(STEP));
    // Auch hier beginnt `E`; gewählt ist der Schlaf schon.
    let count = sent(&app).len();
    tap(&mut app, KeyCode::KeyE);
    assert_eq!(sent(&app).len(), count);
    assert_eq!(sim(&app).lapse().unwrap().until, Some(at));
    assert_eq!(scale(&app), SLEEP_SCALE);
    // Endet der Schlaf, schließt sich der Kasten von selbst.
    tap(&mut app, KeyCode::KeyR);
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 3);
    assert_eq!((panel(&app), task(&app)), (None, None));
}

/// Wen etwas weckt, dem schlägt „Weiterschlafen“ den gestellten Wecker wieder vor, auch wenn
/// er schon näher liegt als eine halbe Stunde. Er klingelt dann auf den Tick genau.
#[test]
fn weiterschlafen_behaelt_den_wecker() {
    let mut app = rested(60.0, SimTime::at(0, 22, 30));
    stand_at(&mut app, BED);
    tap(&mut app, KeyCode::KeyE);
    let alarm = SimTime::at(1, 5, 30);
    while until(&app) > Some(alarm) {
        tap(&mut app, KeyCode::ArrowDown);
    }
    tap(&mut app, KeyCode::KeyE);
    let woken = |app: &mut App, at: SimTime, id: &str| {
        while now(app) < at {
            assert!(runs_lapse(app) || now(app) < SimTime::at(0, 22, 31));
            app.update();
        }
        need(app, id, 1.0);
        assert_eq!(wait_for_end(app), HaltReason::Need { need: id.into() });
        tap(app, KeyCode::KeyR);
        assert!(matches!(panel(app).unwrap().what, What::SleepOn { .. }));
        assert_eq!(until(app), Some(alarm), "{id}");
    };
    woken(&mut app, SimTime::at(1, 2, 0), "thirst");
    tap(&mut app, KeyCode::KeyR);
    // Ohne Ziel weitergeschlafen gilt er noch.
    tap(&mut app, KeyCode::Digit4);
    assert_eq!(sim(&app).lapse().unwrap().until, None);
    woken(&mut app, SimTime::at(1, 5, 15), "bladder");
    // Von dort eine halbe Stunde weiter und zurück, aber nicht davor.
    for (code, want) in [
        (KeyCode::ArrowDown, alarm),
        (KeyCode::ArrowUp, SimTime::at(1, 6, 0)),
        (KeyCode::ArrowDown, alarm),
    ] {
        tap(&mut app, code);
        assert_eq!(until(&app), Some(want));
    }
    tap(&mut app, KeyCode::Enter);
    assert_eq!(sim(&app).lapse().unwrap().until, Some(alarm));
    assert_eq!(wait_for_end(&mut app), HaltReason::Time);
    assert_eq!(now(&app), alarm);
    frames(&mut app, 10);
    assert_eq!(task(&app), None, "aufgewacht");

    // Geweckt und aufgestanden: Fürs Warten zählt der Wecker nicht.
    let mut app = rested(60.0, SimTime::at(0, 23, 10));
    asleep(&mut app);
    need(&mut app, "thirst", 1.0);
    assert!(matches!(wait_for_end(&mut app), HaltReason::Need { .. }));
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 3);
    tap(&mut app, KeyCode::KeyR);
    assert_eq!(panel(&app).unwrap().what, What::Wait);
    assert_eq!(until(&app), Some(SimTime::at(1, 0, 0)));
}

/// Auch beim Warten bleibt das Ziel nach einem Halt vorgeschlagen. Wer selbst beendet, fängt
/// bei der nächsten halben Stunde an.
#[test]
fn weiter_warten_behaelt_das_ziel() {
    let mut app = rested(60.0, SimTime::at(0, 9, 40));
    let goal = SimTime::at(0, 12, 0);
    tap(&mut app, KeyCode::KeyR);
    while until(&app) < Some(goal) {
        tap(&mut app, KeyCode::ArrowUp);
    }
    tap(&mut app, KeyCode::Enter);
    need(&mut app, "thirst", 1.0);
    assert!(matches!(wait_for_end(&mut app), HaltReason::Need { .. }));
    tap(&mut app, KeyCode::KeyR);
    assert_eq!(until(&app), Some(goal));
    tap(&mut app, KeyCode::Enter);
    // Ebenso, solange er noch wartet.
    tap(&mut app, KeyCode::KeyR);
    assert_eq!(until(&app), Some(goal));
    tap(&mut app, KeyCode::KeyR);
    tap(&mut app, KeyCode::Digit1);
    app.update();
    tap(&mut app, KeyCode::KeyR);
    assert_eq!(until(&app), Some(SimTime::at(0, 10, 30)));
}

/// `2` und `3` warten ohne Ziel und wechseln das Tempo, `4` geht nur im Schlaf, `5` nie. Bei
/// offenem Kasten gilt dessen Ziel.
#[test]
fn ziffern_zu_fuss() {
    let mut app = rested(60.0, MORNING);
    let from = logged(&app);
    for (code, text) in [
        (KeyCode::Digit4, lapse_text::ONLY_ASLEEP),
        (KeyCode::Digit5, lapse_text::NO_MAX),
    ] {
        tap(&mut app, code);
        assert_eq!((note(&app), scale(&app)), (text, TimeScale::X1));
    }
    assert_eq!(wishes(&app, from), []);
    tap(&mut app, KeyCode::Digit2);
    assert_eq!(scale(&app), TimeScale::X5);
    let since = sim(&app).lapse().unwrap().since;
    assert_eq!(sim(&app).lapse().unwrap().until, None);
    assert_eq!(line(&app), Some("Du wartest\n1 beendet"));
    tap(&mut app, KeyCode::Digit3);
    assert_eq!(scale(&app), TimeScale::X20);
    for code in [KeyCode::Digit4, KeyCode::Digit5] {
        tap(&mut app, code);
        assert_eq!(scale(&app), TimeScale::X20);
    }
    assert_eq!(sim(&app).lapse().unwrap().since, since, "derselbe");
    tap(&mut app, KeyCode::Digit1);
    app.update();
    assert_eq!((scale(&app), runs_lapse(&app)), (TimeScale::X1, false));
    assert_eq!(line(&app), None, "wer selbst beendet, liest keinen Grund");
    let off = |i: &(SimTime, Intent)| i.1 == Intent::SetLapse(None);
    assert!(!wishes(&app, from).iter().any(off), "das tut schon 1×");

    // Langsamer oder schneller bis zum Ziel im Kasten.
    for (code, want) in [
        (KeyCode::Digit2, TimeScale::X5),
        (KeyCode::Digit3, TimeScale::X20),
    ] {
        tap(&mut app, KeyCode::KeyR);
        let at = until(&app);
        assert!(at.is_some());
        tap(&mut app, code);
        assert_eq!(sim(&app).lapse().unwrap().until, at);
        assert_eq!((scale(&app), panel(&app)), (want, None));
        tap(&mut app, KeyCode::Digit1);
        app.update();
    }

    stand_at(&mut app, BED);
    tap(&mut app, KeyCode::KeyE);
    let at = until(&app);
    tap(&mut app, KeyCode::Digit3);
    frames(&mut app, 3);
    assert_eq!(task(&app), Some(("bed.sleep", true)));
    assert_eq!(
        (scale(&app), sim(&app).lapse().unwrap().until),
        (TimeScale::X20, at)
    );
    tap(&mut app, KeyCode::Digit4);
    assert_eq!(scale(&app), TimeScale::X120);
    // Bei 1× schläft er weiter, und `4` beginnt ohne Wecker.
    tap(&mut app, KeyCode::Digit1);
    frames(&mut app, 3);
    assert!(!runs_lapse(&app) && task(&app).is_some());
    tap(&mut app, KeyCode::Digit4);
    assert_eq!(
        (scale(&app), sim(&app).lapse().unwrap().until),
        (TimeScale::X120, None)
    );
    assert_eq!(line(&app), Some("Du schläfst\n1 beendet"));
    // Aufgestanden gilt wieder 1×.
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 3);
    assert_eq!((task(&app), scale(&app)), (None, TimeScale::X1));
    assert_eq!(line(&app), None, "„Abgebrochen“ steht schon in der Mitte");
    assert!(note(&app).starts_with("Abgebrochen: "), "{}", note(&app));
}

/// Ein neuer Druck auf eine Gehtaste beendet Warten und Schlafen; liegen bleibt er. Gehalten
/// zählt sie nicht. Umsehen und Pause beenden nichts.
#[test]
fn gehen_beendet_umsehen_nicht() {
    for sleeps in [false, true] {
        for code in MOVE_KEYS {
            let mut app = rested(60.0, MORNING);
            if sleeps {
                asleep(&mut app);
            } else {
                key(&mut app, code, true);
                frames(&mut app, 10);
                tap(&mut app, KeyCode::Digit3);
            }
            let rest = foot(&app);
            app.world_mut().resource_mut::<Player>().yaw += 40.0;
            for look in [KeyCode::ArrowLeft, KeyCode::ArrowUp] {
                tap(&mut app, look);
            }
            frames(&mut app, 20);
            tap(&mut app, KeyCode::Space);
            assert!(clock(&app).paused);
            tap(&mut app, KeyCode::Space);
            frames(&mut app, 20);
            assert!(runs_lapse(&app), "{code:?}, Schlaf {sleeps}");
            key(&mut app, code, false);
            app.update();
            tap(&mut app, code);
            app.update();
            assert_eq!((scale(&app), runs_lapse(&app)), (TimeScale::X1, false));
            assert_eq!(line(&app), None);
            frames(&mut app, 30);
            assert_eq!(task(&app).is_some(), sleeps);
            if sleeps {
                assert_eq!(foot(&app), rest);
            }
        }
    }
    // Gehen schließt den Kasten und nimmt eine Wahl zurück, deren Schlaf noch nicht läuft.
    let mut app = rested(144.0, MORNING);
    tap(&mut app, KeyCode::KeyR);
    tap(&mut app, KeyCode::KeyW);
    assert_eq!(panel(&app), None);
    stand_at(&mut app, BED);
    tap(&mut app, KeyCode::KeyE);
    let tick = now(&app);
    while now(&app) == tick {
        app.update();
    }
    key(&mut app, KeyCode::KeyE, true);
    app.update();
    assert!(resting(&app).start.is_some());
    key(&mut app, KeyCode::KeyW, true);
    frames(&mut app, 20);
    assert_eq!(task(&app), Some(("bed.sleep", true)));
    assert_eq!((scale(&app), runs_lapse(&app)), (TimeScale::X1, false));
}

/// Tab behält Tempo und Schlaf und beendet den Zeitraffer, auch in der Pause: Danach hält im
/// Beobachter nichts an. Dort schalten die Ziffern wie immer, auch „Max“, und `R` und `E`
/// öffnen nichts.
#[test]
fn tab_beendet_und_behaelt_das_tempo() {
    for paused in [false, true] {
        let mut app = rested(144.0, MORNING);
        stand_at(&mut app, BED);
        tap(&mut app, KeyCode::KeyE);
        while until(&app) > Some(SimTime::at(0, 8, 0)) {
            tap(&mut app, KeyCode::ArrowDown);
        }
        tap(&mut app, KeyCode::KeyE);
        frames(&mut app, 10);
        let alarm = sim(&app).lapse().unwrap().until.unwrap();
        tap(&mut app, KeyCode::Digit3);
        let from = logged(&app);
        if paused {
            tap(&mut app, KeyCode::Space);
        }
        tap(&mut app, KeyCode::Tab);
        if paused {
            frames(&mut app, 10);
            assert!(wishes(&app, from).is_empty() && runs_lapse(&app));
            tap(&mut app, KeyCode::Space);
        }
        frames(&mut app, 3);
        assert!(!runs_lapse(&app), "Pause {paused}");
        let off: Vec<_> = wishes(&app, from).into_iter().map(|w| w.1).collect();
        assert_eq!(off, [Intent::SetLapse(None)], "einmal, das Tempo bleibt");
        assert_eq!((scale(&app), line(&app)), (TimeScale::X20, None));
        while now(&app) < alarm + 2 {
            app.update();
            assert_eq!(scale(&app), TimeScale::X20, "hält an");
        }
        assert_eq!(sim(&app).last_halt(), None);
        for (code, want) in crate::bridge::SCALE_KEYS {
            tap(&mut app, code);
            assert_eq!(scale(&app), want);
        }
        for code in [KeyCode::KeyR, KeyCode::KeyE] {
            tap(&mut app, code);
            assert_eq!(panel(&app), None);
        }
        // Zurück gilt 1×, und die Ziffern gehören wieder ihm.
        tap(&mut app, KeyCode::Tab);
        assert_eq!(scale(&app), TimeScale::X1);
        tap(&mut app, KeyCode::Digit5);
        assert_eq!(scale(&app), TimeScale::X1);
    }
}

/// Läuft bei 1× noch ein Zeitraffer, endet er mit genau einem Wunsch, ob jemand `1` drückt
/// oder nicht. Sonst hielte er später ohne Anlass an.
#[test]
fn bei_1x_laeuft_keiner() {
    for press in [false, true] {
        let mut app = rested(144.0, MORNING);
        let from = now(&app);
        let at = from + 60;
        let begins = goal(Some(at));
        app.world_mut()
            .resource_mut::<Sim>()
            .0
            .push_intent(from, begins)
            .unwrap();
        while !runs_lapse(&app) {
            app.update();
        }
        let from = logged(&app);
        if press {
            tap(&mut app, KeyCode::Digit1);
        }
        frames(&mut app, 400);
        assert!(now(&app) > at);
        let off: Vec<_> = wishes(&app, from).into_iter().map(|w| w.1).collect();
        assert_eq!(off, [Intent::SetLapse(None)]);
        assert_eq!((sim(&app).last_halt(), line(&app)), (None, None));
    }
}

/// In der Pause beginnt nichts, auch nicht im selben Bild mit der Leertaste und nicht
/// danach. Ein laufender Zeitraffer wechselt dort sein Tempo und endet mit `1` für immer.
#[test]
fn pause() {
    let mut app = rested(144.0, MORNING);
    tap(&mut app, KeyCode::Space);
    let from = logged(&app);
    tap(&mut app, KeyCode::KeyR);
    for code in [KeyCode::Enter, KeyCode::Digit2, KeyCode::Digit3] {
        tap(&mut app, code);
        assert!(panel(&app).is_some(), "der Kasten bleibt offen");
    }
    tap(&mut app, KeyCode::KeyR);
    for code in [KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4] {
        tap(&mut app, code);
    }
    let idle = |app: &mut App| {
        frames(app, 20);
        assert_eq!((scale(app), runs_lapse(app)), (TimeScale::X1, false));
        assert_eq!(wishes(app, from), []);
    };
    tap(&mut app, KeyCode::Space);
    idle(&mut app);
    for code in [KeyCode::Digit2, KeyCode::Enter] {
        tap(&mut app, KeyCode::KeyR);
        for code in [code, KeyCode::Space] {
            key(&mut app, code, true);
        }
        app.update();
        assert!(clock(&app).paused);
        for code in [code, KeyCode::Space] {
            key(&mut app, code, false);
        }
        app.update();
        tap(&mut app, KeyCode::Space);
        idle(&mut app);
    }

    tap(&mut app, KeyCode::Digit2);
    tap(&mut app, KeyCode::Space);
    tap(&mut app, KeyCode::Digit3);
    assert!(clock(&app).paused);
    assert_eq!((scale(&app), runs_lapse(&app)), (TimeScale::X20, true));
    // `1` und gleich wieder `3`: Der alte endet, ein neuer beginnt in der Pause nicht.
    tap(&mut app, KeyCode::Digit1);
    tap(&mut app, KeyCode::Digit3);
    tap(&mut app, KeyCode::Space);
    frames(&mut app, 20);
    assert_eq!((scale(&app), runs_lapse(&app)), (TimeScale::X1, false));

    // Den Schlaf schon gewählt, dann angehalten: Der Wecker folgt nach der Pause.
    stand_at(&mut app, BED);
    tap(&mut app, KeyCode::KeyE);
    let tick = now(&app);
    while now(&app) == tick {
        app.update();
    }
    tap(&mut app, KeyCode::KeyE);
    tap(&mut app, KeyCode::Space);
    frames(&mut app, 20);
    assert!(clock(&app).paused);
    tap(&mut app, KeyCode::Space);
    frames(&mut app, 10);
    assert_eq!((scale(&app), runs_lapse(&app)), (SLEEP_SCALE, true));
}

/// Postfach und Kasten schließen einander, und die Eingabe gilt nur dem offenen.
#[test]
fn postfach_oder_kasten() {
    let mut app = rested(60.0, MORNING);
    let radiator = object_id("mini", RADIATOR);
    let sim_mut = &mut app.world_mut().resource_mut::<Sim>().0;
    assert!(sim_mut.fail_object_for_test(radiator));
    frames(&mut app, 2);
    let open = |app: &App| (app.world().resource::<Post>().open, panel(app).is_some());
    tap(&mut app, KeyCode::KeyP);
    assert_eq!(open(&app), (true, false));
    tap(&mut app, KeyCode::KeyR);
    assert_eq!(open(&app), (false, true));
    frames(&mut app, 3);
    assert_eq!(sim(&app).player_unread(), 0, "geschlossen heißt gelesen");
    tap(&mut app, KeyCode::KeyP);
    assert_eq!(open(&app), (true, false));
    tap(&mut app, KeyCode::Enter);
    frames(&mut app, 3);
    assert!(!runs_lapse(&app));
    assert!(sim(&app).player_defects()[0].reported_at.is_some());
    // Beide Tasten in einem Bild: Es bleibt bei einem Kasten.
    tap(&mut app, KeyCode::KeyP);
    for code in [KeyCode::KeyP, KeyCode::KeyR] {
        key(&mut app, code, true);
    }
    app.update();
    assert_eq!(open(&app), (true, false));
}

/// Post, Defekt und Bedürfnis beenden ihn mit ihrem Satz, die Räumung ohne: Sie steht
/// schon in der Mitte. Danach gelten die Ziffern wie ohne Spieler.
#[test]
fn grund_des_endes() {
    let mut app = rested(60.0, MORNING);
    tap(&mut app, KeyCode::Digit3);
    let sim_mut = &mut app.world_mut().resource_mut::<Sim>().0;
    assert!(sim_mut.fail_object_for_test(object_id("mini", RADIATOR)));
    app.update();
    assert_eq!(scale(&app), TimeScale::X1);
    assert_eq!(line(&app), Some("Angehalten:\netwas ist kaputt"));
    // Ein neuer Beginn räumt den alten Grund weg.
    tap(&mut app, KeyCode::Digit3);
    assert_eq!(line(&app), Some("Du wartest\n1 beendet"));
    need(&mut app, "thirst", 27.9);
    assert!(matches!(wait_for_end(&mut app), HaltReason::Need { .. }));
    assert_eq!(line(&app), Some("Du hast großen Durst"));
    // In der Pause bleibt der Grund stehen, bis er zu lesen war.
    tap(&mut app, KeyCode::Space);
    frames(&mut app, 600);
    assert_eq!(line(&app), Some("Du hast großen Durst"));
    tap(&mut app, KeyCode::Space);

    tap(&mut app, KeyCode::Digit3);
    let household = sim(&app).player_household().unwrap();
    let contract = sim(&app).contracts().of_tenant(household).unwrap().id;
    // Zahltag ist um 08:00.
    let at = SimTime::at(0, 8, 0);
    let sim_mut = &mut app.world_mut().resource_mut::<Sim>().0;
    assert!(sim_mut.force_eviction_for_test(contract, at));
    app.update();
    assert_eq!(line(&app), Some("Angehalten:\ndringende Post"));
    tap(&mut app, KeyCode::Digit3);
    let id = match wait_for_end(&mut app) {
        HaltReason::Message { id } => id,
        reason => panic!("{reason:?}"),
    };
    assert_eq!(sim(&app).player_messages().next_back().unwrap().id, id);
    assert_eq!((sim(&app).player(), line(&app)), (None, None));
    assert_eq!(note(&app), crate::act_text::EVICTED);
    assert_eq!(scale(&app), TimeScale::X1);
    tap(&mut app, KeyCode::KeyR);
    assert_eq!(panel(&app), None);
    tap(&mut app, KeyCode::Digit5);
    assert_eq!(scale(&app), TimeScale::Headless);
}

/// Endet eine Tätigkeit im Zeitraffer, genügt die Meldung „Fertig“.
#[test]
fn taetigkeit_im_zeitraffer() {
    let mut app = rested(60.0, MORNING);
    stand_at(&mut app, FAUCET);
    tap(&mut app, KeyCode::Digit2);
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 2);
    assert_eq!(scale(&app), TimeScale::X5, "weiter im Zeitraffer");
    assert_eq!(wait_for_end(&mut app), HaltReason::InteractionEnded);
    app.update();
    assert_eq!((scale(&app), line(&app)), (TimeScale::X1, None));
    assert!(note(&app).starts_with("Fertig: "), "{}", note(&app));
}

/// Ohne Fokus des Fensters und in Aufnahmen gilt keine Taste.
#[test]
fn ohne_fokus_und_in_aufnahmen() {
    let mut app = rested(60.0, MORNING);
    let window = app.world_mut().spawn((Window::default(), PrimaryWindow));
    let window = window.id();
    let from = logged(&app);
    let press = |app: &mut App| {
        for code in [KeyCode::KeyR, KeyCode::Enter, KeyCode::Digit2] {
            tap(app, code);
        }
        assert_eq!((panel(app), wishes(app, from)), (None, vec![]));
    };
    app.world_mut().get_mut::<Window>(window).unwrap().focused = false;
    press(&mut app);
    app.world_mut().get_mut::<Window>(window).unwrap().focused = true;
    app.world_mut().resource_mut::<Clockwork>().held = true;
    press(&mut app);
    app.world_mut().resource_mut::<Clockwork>().held = false;
    tap(&mut app, KeyCode::Digit2);
    assert_eq!(scale(&app), TimeScale::X5);
}

/// Zufällige Tasten in jeder Folge und im selben Bild: Zu Fuß läuft nie etwas über 1× ohne
/// Zeitraffer, und nie über der Obergrenze.
#[test]
fn nie_schneller_ohne_zeitraffer() {
    use KeyCode::*;
    let codes = [
        Digit1, Digit2, Digit3, Digit4, Digit5, KeyR, KeyE, KeyE, Enter, ArrowDown, KeyP, KeyF,
        KeyW, Space, Space, Tab,
    ];
    let (mut fast, mut slept, mut walked) = (0, 0, 0);
    for (seed, hz) in [(1_u64, 30.0), (2, 60.0), (3, 144.0)] {
        let mut app = rested(hz, MORNING);
        stand_at(&mut app, BED);
        let mut state = seed;
        let mut roll = |n: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % n
        };
        for i in 0..3_000 {
            if i % 150 == 0 {
                for id in ["hunger", "thirst", "bladder", "energy", "hygiene"] {
                    need(&mut app, id, 100.0);
                }
                stand_at_bed_again(&mut app);
            }
            let mut pressed = Vec::new();
            for _ in 0..roll(3) {
                pressed.push(codes[roll(codes.len() as u64) as usize]);
            }
            for &code in &pressed {
                key(&mut app, code, true);
            }
            let before = now(&app);
            app.update();
            for &code in &pressed {
                key(&mut app, code, false);
            }
            let on_foot = *app.world().resource::<ViewMode>() == ViewMode::FirstPerson;
            if !on_foot || clock(&app).paused {
                continue;
            }
            walked += 1;
            if scale(&app) != TimeScale::X1 {
                assert!(runs_lapse(&app), "{hz} Hz, Bild {i}, {pressed:?}");
                assert!(scale(&app) <= sim(&app).max_scale());
                fast += u32::from(now(&app) > before);
                slept += u32::from(scale(&app) == TimeScale::X120);
            }
        }
    }
    eprintln!("{walked} Bilder zu Fuß, {fast} im Zeitraffer, {slept} bei 120×");
    assert!(fast > 300 && slept > 30, "{fast} {slept}");
}

/// Wieder zu Fuß vor dem Bett, ohne die Taste Tab zu zählen.
fn stand_at_bed_again(app: &mut App) {
    if clock(app).paused {
        tap(app, KeyCode::Space);
    }
    if *app.world().resource::<ViewMode>() == ViewMode::Observer {
        tap(app, KeyCode::Tab);
    }
    pace(app, TimeScale::X1);
    if task(app).is_some() {
        tap(app, KeyCode::KeyF);
        frames(app, 10);
    }
    stand_at(app, BED);
}

/// Eine Nacht von acht Stunden dauert bei 120× höchstens zwanzig Sekunden.
#[test]
fn nacht_in_zwanzig_sekunden() {
    let mut app = rested(60.0, SimTime::at(0, 22, 58));
    stand_at(&mut app, BED);
    tap(&mut app, KeyCode::KeyE);
    let mut presses = 0;
    while panel(&app).unwrap().limit(sim(&app)).is_none() {
        tap(&mut app, KeyCode::ArrowUp);
        presses += 1;
        assert!(presses < 60);
    }
    let start = now(&app);
    key(&mut app, KeyCode::KeyE, true);
    let mut seen = 0;
    loop {
        app.update();
        seen += 1;
        if !runs_lapse(&app) && sim(&app).last_halt().is_some() {
            break;
        }
        assert!(seen < 60 * 60, "endet nicht");
    }
    let seconds = f64::from(seen) / 60.0;
    let halt = sim(&app).last_halt().unwrap();
    eprintln!("{seconds} s bis {}", city_scene::clock_text(halt.at));
    assert_eq!(halt.reason, HaltReason::Time);
    assert!(halt.at >= start + (8 * HOUR - 2));
    assert!((15.0..=20.0).contains(&seconds), "{seconds}");
}

/// Eine Nacht mit den Tasten, von Bedürfnissen unterbrochen, spielt sich ohne Abweichung nach.
/// Ohne Test-Eingriff, denn der stünde nicht in der Aufnahme.
#[test]
fn nacht_nachgespielt() {
    let args = game();
    let path = record_path("nacht");
    let mut app = playing(&args, 60.0, SimTime::at(0, 0, 20), Some(&path));
    stand_at(&mut app, BED);
    // Erst wach bleiben, bis ihn etwas drängt, und dann noch bis 07:00.
    tap(&mut app, KeyCode::Digit3);
    let first = wait_for_end(&mut app);
    eprintln!("wach bis {}: {first:?}", city_scene::clock_text(now(&app)));
    tap(&mut app, KeyCode::KeyR);
    for _ in 0..2 {
        tap(&mut app, KeyCode::ArrowUp);
    }
    tap(&mut app, KeyCode::Enter);
    assert_eq!(wait_for_end(&mut app), HaltReason::Time);
    let reasons = sleep_through(&mut app);
    eprintln!("geweckt durch {reasons:?}");
    assert_eq!(reasons.last(), Some(&HaltReason::Time));
    assert!(reasons.iter().any(|r| matches!(r, HaltReason::Need { .. })));
    frames(&mut app, 60);
    let text = std::fs::read_to_string(&path).unwrap();
    let (report, wishes) = replayed(&mut app, &args, &path);
    assert_eq!(report.divergence, None);
    assert_eq!(report.last_equal, Some(now(&app)));
    assert_eq!(wishes, ["bed.sleep"]);
    assert!(text.contains("\"lapse\":{\"until\":"), "{text}");
}

/// `R` schaltet zu Fuß kein Stockwerk, im Beobachter schon und öffnet dort keinen Kasten.
#[test]
fn r_schaltet_zu_fuss_kein_stockwerk() {
    let mut app = rested(60.0, MORNING);
    let floor = |app: &App| app.world().resource::<ViewCut>().floor;
    app.world_mut().resource_mut::<ViewCut>().floor = Some(0);
    tap(&mut app, KeyCode::KeyR);
    assert!(panel(&app).is_some());
    assert_eq!(floor(&app), Some(0));
    tap(&mut app, KeyCode::Tab);
    assert_eq!(panel(&app), None);
    app.world_mut().resource_mut::<ViewCut>().floor = Some(0);
    tap(&mut app, KeyCode::KeyR);
    assert_ne!(floor(&app), Some(0));
    assert_eq!(panel(&app), None);
}

/// Im Autopilot, eingeschaltet mit `O`.
fn steered(app: &mut App) {
    tap(app, KeyCode::KeyO);
    frames(app, 30);
    assert!(sim(app).autopilot_since().is_some());
}

/// Im Autopilot warten `R` und die Ziffern wie von Hand und schalten ihn nicht aus. Was er
/// selbst tut, beendet den Zeitraffer nicht, das Ziel schon.
#[test]
fn autopilot_bis_zum_ziel() {
    let mut app = rested(60.0, MORNING);
    steered(&mut app);
    let at = SimTime::at(0, 12, 0);
    tap(&mut app, KeyCode::KeyR);
    assert_eq!(panel(&app).unwrap().what, What::Wait);
    while until(&app) < Some(at) {
        tap(&mut app, KeyCode::ArrowUp);
    }
    tap(&mut app, KeyCode::Enter);
    let since = sim(&app).lapse().unwrap().since;
    assert_eq!(line(&app), Some("Zeitraffer bis 12:00\n1 beendet"));
    for (code, want) in [
        (KeyCode::Digit2, TimeScale::X5),
        (KeyCode::Digit5, TimeScale::X5),
        (KeyCode::Digit3, TimeScale::X20),
    ] {
        tap(&mut app, code);
        assert_eq!(scale(&app), want);
    }
    let mut done = std::collections::BTreeSet::new();
    while runs_lapse(&app) {
        assert_eq!(sim(&app).lapse().unwrap().since, since, "derselbe");
        assert!(sim(&app).autopilot() && scale(&app) == TimeScale::X20);
        done.extend(sim(&app).player_task().map(|t| t.interaction));
        app.update();
    }
    assert!(done.len() >= 3, "{done:?}");
    assert_eq!((now(&app), scale(&app)), (at, TimeScale::X1));
    assert_eq!(line(&app), Some("12:00 – fertig gewartet"));
    assert!(sim(&app).autopilot(), "er bleibt an");
}

/// Schläft er im Autopilot, bietet `R` keinen Wecker, denn er steht nach seinem Plan auf. `4`
/// geht nur bis dahin, danach gilt 20×.
#[test]
fn autopilot_im_schlaf() {
    let mut app = rested(60.0, SimTime::at(1, 0, 30));
    need(&mut app, "energy", 30.0);
    steered(&mut app);
    let sleeps = |app: &App| {
        let task = sim(app).player_task();
        task.is_some_and(|t| t.interaction == "bed.sleep")
    };
    tap(&mut app, KeyCode::Digit3);
    for _ in 0..600 {
        if sim(&app).max_scale() == TimeScale::X120 {
            break;
        }
        app.update();
    }
    assert!(sleeps(&app));
    tap(&mut app, KeyCode::KeyR);
    assert_eq!(panel(&app).unwrap().what, What::Wait);
    tap(&mut app, KeyCode::KeyR);
    tap(&mut app, KeyCode::Digit4);
    assert_eq!(scale(&app), TimeScale::X120);
    assert_eq!(line(&app), Some("Zeitraffer\n1 beendet"));
    while sleeps(&app) {
        assert!(now(&app) < SimTime::at(1, 12, 0));
        app.update();
    }
    app.update();
    assert!(runs_lapse(&app), "Aufstehen hält nicht an");
    assert_eq!(scale(&app), TimeScale::X20);
}

/// Was die drei Tasten, die den Autopilot ausschalten, mit dem Zeitraffer tun: Gehen und `F`
/// beenden ihn. Mit `O` wartet der Spieler von Hand weiter, bis die Tätigkeit endet.
#[test]
fn autopilot_aus_im_zeitraffer() {
    for off in [KeyCode::KeyW, KeyCode::KeyO, KeyCode::KeyF] {
        let mut app = rested(60.0, MORNING);
        need(&mut app, "hunger", 30.0);
        steered(&mut app);
        tap(&mut app, KeyCode::Digit3);
        let cooks = |app: &App| runs(sim(app), "stove.cook");
        for _ in 0..3_000 {
            if cooks(&app) {
                break;
            }
            app.update();
        }
        assert!(cooks(&app) && runs_lapse(&app));
        tap(&mut app, off);
        frames(&mut app, 2);
        assert!(!sim(&app).autopilot());
        if off != KeyCode::KeyO {
            assert_eq!((scale(&app), runs_lapse(&app)), (TimeScale::X1, false));
            assert_eq!(line(&app), None);
            continue;
        }
        assert_eq!(line(&app), Some("Du wartest\n1 beendet"));
        assert_eq!(wait_for_end(&mut app), HaltReason::InteractionEnded);
        assert_eq!(scale(&app), TimeScale::X1);
    }
}
