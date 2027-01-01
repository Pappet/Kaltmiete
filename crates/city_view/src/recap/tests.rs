//! Die Seite mit den Tasten des Spiels, im Viertel mit Spieler und Physik.

use super::*;
use crate::act::tests::{
    MORNING, clock, playing, record_path, replayed, sent, stand_at, task, town,
};
use crate::locks::tests::{foot, game, now};
use crate::player::tests::{frames, key, tap};
use crate::shutter::PASSIVE;
use city_core::{Intent, TimeScale};
use city_sim::object_id;

const BED: &str = "a_flat_2_bed";
const NIGHT: SimTime = SimTime::at(0, 23, 0);
const HOUR: u64 = SimTime::TICKS_PER_HOUR;

fn review(app: &App) -> &Review {
    app.world().resource()
}

fn review_mut(app: &mut App) -> Mut<'_, Review> {
    app.world_mut().resource_mut()
}

fn intents(app: &App) -> usize {
    clock(app).log.entries.len()
}

/// Lässt ihn ohne die Ansicht `hours` lang schlafen und weckt ihn.
fn sleep(app: &mut App, hours: u64) {
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    let choose = Intent::ChooseInteraction {
        object: object_id("mini", BED),
        interaction: "bed.sleep".into(),
    };
    sim.push_intent(sim.now(), choose).unwrap();
    sim.run_until(sim.now() + hours * HOUR, true);
    assert!(sim.player_task().is_some());
    sim.push_intent(sim.now(), Intent::AbortInteraction)
        .unwrap();
    sim.step();
}

/// Das Spiel, in dem er am Bett steht und Rückblicke von selbst kommen.
fn night(hz: f64) -> App {
    let mut app = town(hz, NIGHT);
    review_mut(&mut app).auto = true;
    stand_at(&mut app, BED);
    app
}

/// Wartet die Sperre ab.
fn unlock(app: &mut App, hz: f64) {
    frames(app, (f64::from(LOCK_SECONDS) * hz) as u32 + 2);
    assert!(review(app).open && review(app).unlocked());
}

/// Mit den Tasten geschlafen und mit `F` aufgestanden. `F` oder eine Gehtaste bleibt gehalten: Die Seite kommt einmal, die Zeit und der Spieler stehen, und weder die gehaltene
/// Taste noch ihre Wiederholung schließt sie. Der nächste Druck schließt, und das Spiel geht
/// weiter, wie es war.
#[test]
fn aufwachen_mit_gehaltener_taste() {
    for hz in [30.0, 60.0, 144.0] {
        for held in [KeyCode::KeyF, KeyCode::KeyW] {
            let mut app = night(hz);
            let needs: Vec<_> = crate::walk_tests::registry()
                .needs
                .keys()
                .cloned()
                .collect();
            let sim = &mut app.world_mut().resource_mut::<Sim>().0;
            let player = sim.player().unwrap();
            for need in needs {
                assert!(sim.set_need_for_test(player, &need, 100.0));
            }
            tap(&mut app, KeyCode::KeyE);
            tap(&mut app, KeyCode::KeyE);
            // Drei Ticks, auch bei 144 Hz.
            frames(&mut app, (0.1 * hz) as u32 + 1);
            let begun = now(&app);
            assert_eq!(task(&app), Some(("bed.sleep", true)));
            while now(&app) < begun + 5 * HOUR {
                app.update();
                assert!(!review(&app).open, "er schläft noch");
            }
            key(&mut app, held, true);
            if held != KeyCode::KeyF {
                app.update();
                assert!(!review(&app).open, "die Gehtaste weckt nicht");
                key(&mut app, KeyCode::KeyF, true);
            }
            let mut waited = 0;
            while !review(&app).open {
                app.update();
                waited += 1;
                assert!(waited < 60, "{held:?}: {:?}", task(&app));
            }
            // Im Tick des Aufwachens, mit dem Rest des Bilds.
            let (at, stood, sends) = (now(&app), foot(&app), intents(&app));
            assert_eq!(data(self::sim(&app)).unwrap().closed.until.day(), 1);
            for i in 0..(2.0 * hz) as u32 {
                if i % 3 == 0 {
                    // Die Tastatur wiederholt eine gehaltene Taste.
                    key(&mut app, held, true);
                }
                app.update();
                assert!(review(&app).open);
            }
            assert_eq!((now(&app), intents(&app)), (at, sends), "die Zeit steht");
            assert!(foot(&app).distance(stood) < 0.01, "er steht");
            key(&mut app, held, false);
            key(&mut app, KeyCode::KeyF, false);
            app.update();
            tap(&mut app, KeyCode::KeyJ);
            assert!(!review(&app).open && !clock(&app).paused);
            frames(&mut app, hz as u32);
            assert!(now(&app) > at && !review(&app).open);
            assert_eq!(clock(&app).scale, TimeScale::X1);
        }
    }
}

fn sim(app: &App) -> &SimWorld {
    &app.world().resource::<Sim>().0
}

/// Die Taste, die schließt, tut sonst nichts, auch nicht gehalten und wiederholt: `E` am
/// Bett öffnet keinen Wecker, die Leertaste pausiert nicht, `P` öffnet kein Postfach, Tab
/// wechselt die Ansicht nicht. Der nächste Druck gilt wieder.
#[test]
fn schliessende_taste_tut_sonst_nichts() {
    for hz in [30.0, 60.0, 144.0] {
        let mut app = night(hz);
        for code in [
            KeyCode::KeyE,
            KeyCode::Space,
            KeyCode::KeyP,
            KeyCode::Tab,
            KeyCode::KeyR,
            KeyCode::Digit2,
        ] {
            review_mut(&mut app).seen = Some(None);
            if review(&app).seen.is_some() && data(sim(&app)).is_none() {
                sleep(&mut app, 5);
            }
            app.update();
            assert!(review(&app).open, "{code:?}");
            unlock(&mut app, hz);
            let begun = sent(&app).len();
            key(&mut app, code, true);
            app.update();
            assert!(!review(&app).open, "{code:?}");
            for i in 0..hz as u32 {
                if i % 2 == 0 {
                    key(&mut app, code, true);
                }
                app.update();
                let pressed = app.world().resource::<ButtonInput<KeyCode>>();
                assert!(pressed.pressed(code) && !pressed.just_pressed(code));
            }
            key(&mut app, code, false);
            app.update();
            assert_eq!(sent(&app).len(), begun, "{code:?}");
            assert!(!clock(&app).paused && !app.world().resource::<Post>().open);
            assert_eq!(*app.world().resource::<ViewMode>(), ViewMode::FirstPerson);
            let resting = app.world().resource::<crate::lapse::Resting>();
            assert!(resting.panel.is_none() && sim(&app).lapse().is_none());
        }
        tap(&mut app, KeyCode::KeyP);
        assert!(app.world().resource::<Post>().open);
    }
}

/// Ruckelt es, kommen Wiederholung und Loslassen im selben Bild nach dem Schließen, oder
/// alles schon in dem davor. Auch dann war es kein neuer Druck.
#[test]
fn wiederholung_und_loslassen_in_einem_bild() {
    let mut app = night(60.0);
    sleep(&mut app, 5);
    for early in [false, true] {
        review_mut(&mut app).seen = Some(None);
        app.update();
        unlock(&mut app, 60.0);
        key(&mut app, KeyCode::Space, true);
        if !early {
            app.update();
            assert!(!review(&app).open);
        }
        key(&mut app, KeyCode::Space, true);
        key(&mut app, KeyCode::Space, false);
        app.update();
        frames(&mut app, 3);
        assert!(!review(&app).open && !clock(&app).paused, "{early}");
        tap(&mut app, KeyCode::Space);
        assert!(clock(&app).paused, "der nächste Druck gilt");
        tap(&mut app, KeyCode::Space);
        assert!(!clock(&app).paused);
    }
}

/// Wer mit einer Gehtaste schließt und sie hält, geht danach los.
#[test]
fn gehtaste_schliesst_und_geht() {
    let mut app = night(60.0);
    sleep(&mut app, 5);
    app.update();
    unlock(&mut app, 60.0);
    let stood = foot(&app);
    key(&mut app, KeyCode::KeyS, true);
    app.update();
    assert!(!review(&app).open && foot(&app).distance(stood) < 0.01);
    frames(&mut app, 60);
    assert!(foot(&app).distance(stood) > 0.3, "{}", foot(&app));
}

/// In der Sperre schließt nichts, auch später nicht dieselbe gehaltene Taste. Wer das
/// Fenster wechselt, schließt auch danach nicht.
#[test]
fn sperre_und_fensterwechsel() {
    for hz in [30.0, 60.0, 144.0] {
        let mut app = night(hz);
        sleep(&mut app, 5);
        app.update();
        assert!(review(&app).open);
        key(&mut app, KeyCode::Space, true);
        unlock(&mut app, hz);
        for code in PASSIVE {
            tap(&mut app, code);
            assert!(review(&app).open, "{code:?}");
        }
        key(&mut app, KeyCode::Space, false);
        app.update();
        tap(&mut app, KeyCode::Space);
        assert!(!review(&app).open && !clock(&app).paused);
    }
}

/// Alt+Tab, Super mit einer Taste und Umschalt+Druck gelten nicht dem Spiel. Ist Alt
/// wieder los, schließt der nächste Druck.
#[test]
fn fensterkuerzel_schliessen_nicht() {
    let mut app = night(60.0);
    sleep(&mut app, 5);
    app.update();
    unlock(&mut app, 60.0);
    for (with, code) in [
        (KeyCode::AltLeft, KeyCode::Tab),
        (KeyCode::AltRight, KeyCode::Space),
        (KeyCode::SuperLeft, KeyCode::KeyL),
        (KeyCode::SuperRight, KeyCode::ArrowLeft),
        (KeyCode::ShiftLeft, KeyCode::PrintScreen),
        (KeyCode::ShiftRight, KeyCode::PrintScreen),
    ] {
        // In einzelnen Bildern, dann alles in einem.
        for step in [true, false] {
            for (code, down) in [(with, true), (code, true), (code, false), (with, false)] {
                key(&mut app, code, down);
                if step {
                    app.update();
                    assert!(review(&app).open, "{with:?} {code:?}");
                }
            }
            app.update();
            assert!(review(&app).open, "{with:?} {code:?}");
        }
    }
    tap(&mut app, KeyCode::Tab);
    assert!(!review(&app).open);
    assert_eq!(*app.world().resource::<ViewMode>(), ViewMode::FirstPerson);
}

/// Bei Alt+Tab geht das Loslassen ans andere Fenster. Danach schließt der nächste Druck.
#[test]
fn fokus_weg_ohne_loslassen() {
    for with in [KeyCode::AltLeft, KeyCode::SuperLeft] {
        let mut app = night(60.0);
        sleep(&mut app, 5);
        app.update();
        unlock(&mut app, 60.0);
        key(&mut app, with, true);
        app.update();
        key(&mut app, KeyCode::Tab, true);
        app.world_mut().write_message(KeyboardFocusLost);
        app.update();
        assert!(review(&app).open);
        tap(&mut app, KeyCode::Space);
        assert!(!review(&app).open, "{with:?}");
    }
}

/// Einblendungen warten, bis die Seite zu ist, und laufen dann weiter.
#[test]
fn einblendungen_warten() {
    use crate::act::Note;
    use crate::post::Toast;
    use crate::post_text::ToastText;
    let mut app = night(60.0);
    sleep(&mut app, 5);
    app.update();
    assert!(review(&app).open);
    let left = |app: &App| {
        let world = app.world();
        (
            world.resource::<Note>().left,
            world.resource::<Toast>().left,
        )
    };
    let mut note = app.world_mut().resource_mut::<Note>();
    (note.text, note.left) = ("Hinweis".into(), 3.0);
    let text = ToastText {
        heading: "Mahnung".into(),
        titles: Vec::new(),
    };
    let mut toast = app.world_mut().resource_mut::<Toast>();
    (toast.text, toast.left) = (Some(text), 6.0);
    frames(&mut app, 600);
    assert_eq!(left(&app), (3.0, 6.0));
    tap(&mut app, KeyCode::Space);
    frames(&mut app, 60);
    let (note, toast) = left(&app);
    assert!(
        (1.8..2.1).contains(&note) && (4.8..5.1).contains(&toast),
        "{note} {toast}"
    );
    frames(&mut app, 360);
    let world = app.world();
    assert!(world.resource::<Note>().text.is_empty());
    assert!(world.resource::<Toast>().text.is_none());
}

/// Gibt es ihn nicht mehr, endet auch der Autopilot: Zu Fuß kommt der letzte Rückblick
/// trotzdem, im Beobachter nicht.
#[test]
fn ohne_spieler_im_autopilot() {
    for mode in [ViewMode::FirstPerson, ViewMode::Observer] {
        let mut app = night(60.0);
        app.insert_resource(mode);
        let mut clock = app.world_mut().resource_mut::<Clockwork>();
        clock.acts.push(Intent::SetAutopilot(true));
        frames(&mut app, 5);
        assert!(steers(sim(&app), self::clock(&app)) && !review(&app).open);
        let sim = &mut app.world_mut().resource_mut::<Sim>().0;
        let player = sim.player().unwrap();
        assert!(sim.despawn_agent(player));
        frames(&mut app, 5);
        assert_eq!(data(self::sim(&app)).unwrap().closed.closing.cents(), 0);
        let walks = mode == ViewMode::FirstPerson;
        assert_eq!(review(&app).open, walks);
        assert_eq!(self::clock(&app).paused, walks);
    }
}

/// Unter vier Stunden, abgeschaltet, im Autopilot und im Beobachter kommt sie nicht.
#[test]
fn kommt_nicht_von_selbst() {
    let mut app = night(60.0);
    sleep(&mut app, 3);
    frames(&mut app, 3);
    assert!(!review(&app).open && data(sim(&app)).is_none());

    review_mut(&mut app).auto = false;
    sleep(&mut app, 5);
    frames(&mut app, 3);
    assert!(!review(&app).open && data(sim(&app)).is_some());

    // Eingeschaltet kommt der alte nicht nach.
    review_mut(&mut app).auto = true;
    frames(&mut app, 3);
    assert!(!review(&app).open);

    let mut app = night(60.0);
    app.insert_resource(ViewMode::Observer);
    sleep(&mut app, 5);
    frames(&mut app, 3);
    assert!(!review(&app).open && !clock(&app).paused);

    let mut app = night(60.0);
    sleep(&mut app, 5);
    app.world_mut()
        .resource_mut::<Clockwork>()
        .acts
        .push(Intent::SetAutopilot(true));
    // Im selben Bild übernimmt der Autopilot, und der Rückblick ist neu.
    app.update();
    assert!(steers(sim(&app), clock(&app)) && data(sim(&app)).is_some());
    assert!(!review(&app).open);
}

/// `B` im Postfach öffnet sie wieder, das Postfach bleibt darunter offen. `U` schaltet ab.
/// Ohne Rückblick und ohne Postfach tun beide nichts. Eine Pause von vorher bleibt.
#[test]
fn aus_dem_postfach() {
    let mut app = night(60.0);
    tap(&mut app, KeyCode::KeyP);
    for code in [KeyCode::KeyB, KeyCode::KeyU] {
        tap(&mut app, code);
    }
    assert!(!review(&app).open && review(&app).auto);
    tap(&mut app, KeyCode::KeyP);
    sleep(&mut app, 5);
    app.update();
    unlock(&mut app, 60.0);
    tap(&mut app, KeyCode::Escape);
    tap(&mut app, KeyCode::KeyB);
    assert!(!review(&app).open);
    tap(&mut app, KeyCode::Space);
    assert!(clock(&app).paused);
    tap(&mut app, KeyCode::KeyP);
    tap(&mut app, KeyCode::KeyU);
    assert!(!review(&app).auto);
    key(&mut app, KeyCode::KeyB, true);
    app.update();
    assert!(review(&app).open);
    unlock(&mut app, 60.0);
    key(&mut app, KeyCode::KeyB, false);
    app.update();
    tap(&mut app, KeyCode::KeyP);
    assert!(!review(&app).open && app.world().resource::<Post>().open);
    assert!(clock(&app).paused, "die eigene Pause");
}

/// Eine Fahrt mit Rückblick spielt bitgleich nach, und sie enthält davon nichts.
#[test]
fn nachspielen_bleibt_gleich() {
    let args = game();
    let path = record_path("rueckblick");
    let mut app = playing(&args, 60.0, MORNING, Some(&path));
    review_mut(&mut app).auto = true;
    stand_at(&mut app, BED);
    tap(&mut app, KeyCode::KeyE);
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 2);
    let begun = now(&app);
    while now(&app) < begun + 4 * HOUR + 1 {
        app.update();
        if sim(&app).lapse().is_none() {
            // Ein rotes Bedürfnis hält an, er schläft weiter.
            tap(&mut app, KeyCode::KeyR);
            tap(&mut app, KeyCode::Enter);
        }
    }
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 3);
    unlock(&mut app, 60.0);
    tap(&mut app, KeyCode::KeyG);
    assert!(!review(&app).open);
    frames(&mut app, 120);
    let (report, wishes) = replayed(&mut app, &args, &path);
    assert_eq!(
        (report.divergence, wishes),
        (None, vec!["bed.sleep".into(), "F".into()])
    );
}
