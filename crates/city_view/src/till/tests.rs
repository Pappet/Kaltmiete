//! Kassieren mit den Tasten des Spiels, in der Vorlage `kasse_uebernehmen`.

use super::*;
use crate::act::Offer;
use crate::act::tests::{clock, note, playing_scenario, record_path, replayed, sim, task};
use crate::args::{self, Args};
use crate::intent_log::LogEntry;
use crate::locks::tests::now;
use crate::player::Player;
use crate::player::tests::{frames, key, tap};
use crate::recap::Review;
use crate::till_flow::{PIECES, change_pieces};
use bevy::ecs::system::RunSystemOnce;
use city_core::Money;
use city_sim::player::HaltReason;
use std::path::Path;

/// Das Spiel in der Vorlage, der Spieler hinter der Theke.
fn shop(path: Option<&Path>) -> (App, Args) {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scenarios/start/kasse_uebernehmen.ron"
    );
    let args = args::parse(["--scenario", file].map(String::from)).unwrap();
    let mut scenario = crate::read_scenario(&args).unwrap();
    let args = crate::entry::start_of(&args, &mut scenario).unwrap();
    let at = scenario.start_time().unwrap().unwrap();
    let app = playing_scenario(&args, scenario, 60.0, at, path);
    (app, args)
}

fn desk(app: &App) -> &Desk {
    app.world().resource()
}

fn sale(app: &App) -> &Sale {
    &desk(app).serving.as_ref().expect("niemand bezahlt").sale
}

/// Übernimmt die Kasse, ohne sich zu bewegen.
fn take_over(app: &mut App) {
    frames(app, 5);
    let offer = app.world().resource::<Offer>();
    let (_, row) = offer.chosen().expect("die Theke liegt im Fadenkreuz");
    assert_eq!(
        (row.name.as_str(), &row.blocked),
        ("Kasse übernehmen", &None)
    );
    assert_eq!(offer.rows.len(), 1);
    tap(app, KeyCode::KeyE);
    frames(app, 3);
    assert!(desk(app).on_duty, "{}", note(app));
}

fn wait_for(app: &mut App, what: impl Fn(&App) -> bool) -> u32 {
    for n in 0..60 * 240 {
        if what(app) {
            return n;
        }
        app.update();
    }
    panic!("vier Minuten gewartet, Stand {:?}", desk(app));
}

fn next_customer(app: &mut App) {
    wait_for(app, |app| desk(app).busy());
}

/// Tippt bis zum Wechselgeld und legt es richtig hin, ohne herauszugeben.
fn lay_change(app: &mut App) {
    while sale(app).step != Step::Change {
        tap(app, KeyCode::Enter);
    }
    for to in change_pieces(sale(app).given - sale(app).total) {
        while sale(app).pick != to {
            let up = sale(app).pick < to;
            let way = if up {
                KeyCode::ArrowRight
            } else {
                KeyCode::ArrowLeft
            };
            tap(app, way);
        }
        tap(app, KeyCode::ArrowUp);
    }
    assert_eq!(sale(app).error(), Money::ZERO);
}

/// Was an der Kasse und zum Zeitraffer hinausging.
fn wishes(app: &App) -> Vec<Intent> {
    let entries = clock(app).log.entries.iter();
    let own = entries.filter_map(|e| match e {
        LogEntry::Intent(
            _,
            i @ (Intent::CompleteInteraction { .. }
            | Intent::AutomateInteraction
            | Intent::SetLapse(_)),
        ) => Some(i.clone()),
        _ => None,
    });
    own.collect()
}

/// Zwei Kunden mit den Tasten, einer richtig und einer zu wenig. Danach läuft der Rest mit
/// 20× nach.
#[test]
fn kassieren_mit_tasten() {
    let (mut app, _) = shop(None);
    take_over(&mut app);
    next_customer(&mut app);
    assert_eq!(clock(&app).scale, TimeScale::X1);
    let look = |app: &App| {
        let player = app.world().resource::<Player>();
        (player.yaw, player.pitch)
    };
    let before = look(&app);
    lay_change(&mut app);
    // Die Pfeile gehören der Kasse, der Zeitraffer ruht.
    key(&mut app, KeyCode::ArrowLeft, true);
    frames(&mut app, 3);
    key(&mut app, KeyCode::ArrowLeft, false);
    for code in [KeyCode::KeyR, KeyCode::Digit3] {
        tap(&mut app, code);
    }
    assert_eq!(look(&app), before);
    assert!(app.world().resource::<Resting>().panel.is_none());
    assert_eq!((clock(&app).scale, wishes(&app).len()), (TimeScale::X1, 0));

    // So schnell tippt niemand: Es bleibt Mindestdauer übrig.
    let since = desk(&app).serving.as_ref().unwrap().since;
    assert!(now(&app) < since + 60, "{:?} seit {since:?}", now(&app));
    tap(&mut app, KeyCode::Enter);
    let first = desk(&app).last.clone();
    assert_eq!(
        first.as_deref(),
        Some("Wechselgeld stimmt · Qualität 100 %")
    );
    let frames_left = wait_for(&mut app, |app| {
        sim(app).player_till().unwrap().customer.is_none()
    });
    let fast = wishes(&app).contains(&Intent::SetLapse(Some(LapseGoal { until: None })));
    assert!(fast && frames_left < 15, "{frames_left} Bilder");
    assert!(matches!(
        sim(&app).last_halt().unwrap().reason,
        HaltReason::InteractionEnded
    ));
    frames(&mut app, 2);
    assert_eq!(clock(&app).scale, TimeScale::X1);
    assert_eq!(note(&app), "", "kein „Fertig“ je Kunde");

    next_customer(&mut app);
    lay_change(&mut app);
    tap(&mut app, KeyCode::ArrowDown);
    let missing = sale(&app).error();
    if missing == Money::ZERO {
        // Passend bezahlt: Es gibt nichts zurückzunehmen, also zu viel.
        tap(&mut app, KeyCode::ArrowUp);
    }
    tap(&mut app, KeyCode::Enter);
    let last = desk(&app).last.clone().unwrap();
    assert!(last.contains("herausgegeben"), "{last}");
    let done = |i: &Intent| match i {
        Intent::CompleteInteraction { quality, .. } => Some(*quality),
        _ => None,
    };
    let quality: Vec<_> = wishes(&app).iter().filter_map(done).collect();
    assert_eq!(quality.len(), 2);
    assert!(quality[0] == 1.0 && quality[1] < 0.9, "{quality:?}");

    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 5);
    assert!(!desk(&app).on_duty && task(&app).is_none());
    assert_eq!(note(&app), "Du hast die Kasse verlassen");
}

/// Beginnt der Rest und drückt er im selben Bild eine Ziffer, gilt sein Tempo.
#[test]
fn ziffer_geht_vor_dem_rest() {
    let (mut app, _) = shop(None);
    take_over(&mut app);
    next_customer(&mut app);
    lay_change(&mut app);
    key(&mut app, KeyCode::Enter, true);
    // Erst wenn die Simulation den Abschluss gerechnet hat, beginnt der Rest im nächsten Bild.
    wait_for(&mut app, |app| {
        let customer = sim(app).player_till().unwrap().customer;
        customer.is_some_and(|c| !c.active)
    });
    assert_eq!(
        (desk(&app).rushed, clock(&app).scale),
        (None, TimeScale::X1)
    );
    assert!(sim(&app).lapse().is_none());
    key(&mut app, KeyCode::Digit2, true);
    app.update();
    // Beide haben in diesem Bild einen Zeitraffer gewünscht.
    let lapse = Intent::SetLapse(Some(LapseGoal { until: None }));
    assert!(desk(&app).rushed.is_some());
    assert_eq!(wishes(&app)[1..], [lapse.clone(), lapse]);
    assert_eq!(clock(&app).scale, TimeScale::X5);
}

/// Ein Kunde von Hand, einer abgegeben, einer stehen gelassen: Die Aufnahme spielt bitgleich
/// nach.
#[test]
fn aufnahme_spielt_nach() {
    let path = record_path("kassieren");
    let (mut app, args) = shop(Some(&path));
    take_over(&mut app);
    for last in [KeyCode::Enter, KeyCode::KeyK, KeyCode::KeyF] {
        next_customer(&mut app);
        lay_change(&mut app);
        tap(&mut app, last);
        wait_for(&mut app, |app| desk(app).serving.is_none());
    }
    frames(&mut app, 5);
    assert!(!desk(&app).on_duty);
    let (report, wishes) = replayed(&mut app, &args, &path);
    assert_eq!(report.divergence, None);
    assert_eq!(wishes, ["checkout.pay", "F"]);
}

/// `K` gibt mittendrin ab, die Pause hält an, ohne etwas zu verschlucken, und wer nichts
/// tut, auf den wartet die Kundschaft.
#[test]
fn abgeben_pause_und_zeit() {
    let (mut app, _) = shop(None);
    take_over(&mut app);
    next_customer(&mut app);
    tap(&mut app, KeyCode::Enter);
    let step = sale(&app).step;
    tap(&mut app, KeyCode::Space);
    for code in [KeyCode::Enter, KeyCode::KeyK] {
        tap(&mut app, code);
    }
    assert_eq!((sale(&app).step, wishes(&app).len()), (step, 0));
    tap(&mut app, KeyCode::Space);
    tap(&mut app, KeyCode::KeyK);
    assert_eq!(wishes(&app)[0], Intent::AutomateInteraction);
    assert_eq!(desk(&app).last.as_deref(), Some("Automatisch kassiert"));
    wait_for(&mut app, |app| desk(app).serving.is_none());

    next_customer(&mut app);
    lay_change(&mut app);
    // Abschluss und Pause im selben Bild: Er geht nicht hinaus und bleibt zu tun.
    key(&mut app, KeyCode::Space, true);
    tap(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Space, false);
    frames(&mut app, 2);
    assert!(clock(&app).paused && desk(&app).busy(), "{:?}", desk(&app));
    tap(&mut app, KeyCode::Space);
    tap(&mut app, KeyCode::Enter);
    assert!(!desk(&app).busy());

    wait_for(&mut app, |app| desk(app).serving.is_none());
    next_customer(&mut app);
    // Früher war nach neun Sekunden Schluss. Es kostet auch keine Qualität.
    let since = desk(&app).serving.as_ref().unwrap().since;
    frames(&mut app, 60 * 60);
    assert_eq!(desk(&app).open().map(|s| s.since), Some(since));
    lay_change(&mut app);
    tap(&mut app, KeyCode::Enter);
    let last = desk(&app).last.as_deref();
    assert_eq!(last, Some("Wechselgeld stimmt · Qualität 100 %"));
    wait_for(&mut app, |app| desk(app).serving.is_none());
    assert!(desk(&app).on_duty);
}

/// Pause im Bild nach dem Abschluss: Der Rest beginnt erst danach, und nie bleibt 20× ohne
/// Zeitraffer stehen, denn dann liefe die Kundschaft an ihm vorbei.
#[test]
fn pause_nach_dem_abschluss() {
    let (mut app, _) = shop(None);
    take_over(&mut app);
    next_customer(&mut app);
    lay_change(&mut app);
    key(&mut app, KeyCode::Enter, true);
    // Bis der Abschluss gerechnet ist, der Rest aber noch nicht läuft.
    let done = |app: &App| {
        let customer = sim(app).player_till().unwrap().customer;
        customer.is_some_and(|c| !c.active)
    };
    wait_for(&mut app, done);
    key(&mut app, KeyCode::Enter, false);
    tap(&mut app, KeyCode::Space);
    frames(&mut app, 5);
    let still = |app: &App| {
        (
            clock(app).paused,
            clock(app).scale,
            sim(app).lapse().is_some(),
        )
    };
    assert_eq!(still(&app), (true, TimeScale::X1, false));
    assert!(done(&app));
    tap(&mut app, KeyCode::Space);
    let took = wait_for(&mut app, |app| desk(app).serving.is_none());
    assert!(took < 15, "{took} Bilder");
    frames(&mut app, 2);
    assert_eq!(still(&app), (false, TimeScale::X1, false));

    // Automatik und Pause im selben Bild: Er scannt danach weiter, wo er war.
    next_customer(&mut app);
    let before = (sale(&app).clone(), desk(&app).last.clone());
    key(&mut app, KeyCode::Space, true);
    tap(&mut app, KeyCode::KeyK);
    key(&mut app, KeyCode::Space, false);
    frames(&mut app, 2);
    assert!(clock(&app).paused);
    assert_eq!((sale(&app).clone(), desk(&app).last.clone()), before);
}

/// Der Tagesrückblick über der Kasse: Der Kunde läuft nicht ab, keine Taste kommt durch,
/// auch nicht die, die schließt, und der Rest beginnt erst danach.
#[test]
fn rueckblick_ueber_der_kasse() {
    let open = |app: &mut App| {
        app.world_mut()
            .run_system_once(
                |keys: Res<ButtonInput<KeyCode>>,
                 mut clock: ResMut<Clockwork>,
                 mut review: ResMut<Review>| review.show(&keys, &mut clock),
            )
            .unwrap();
    };
    let reading = |app: &App| app.world().resource::<Review>().open;
    let (mut app, _) = shop(None);
    take_over(&mut app);
    next_customer(&mut app);
    lay_change(&mut app);
    let state = |app: &App| (now(app), desk(app).clone(), wishes(app).len());
    let before = state(&app);
    open(&mut app);
    for code in [KeyCode::KeyK, KeyCode::ArrowUp, KeyCode::ArrowLeft] {
        tap(&mut app, code);
    }
    frames(&mut app, 60 * 10);
    assert!(reading(&app));
    assert_eq!(state(&app), before);
    tap(&mut app, KeyCode::Enter);
    assert!(!reading(&app) && !clock(&app).paused);
    frames(&mut app, 2);
    assert_eq!(state(&app).1, before.1);
    assert!(wishes(&app).is_empty());

    key(&mut app, KeyCode::Enter, true);
    let done = |app: &App| {
        let customer = sim(app).player_till().unwrap().customer;
        customer.is_some_and(|c| !c.active)
    };
    wait_for(&mut app, done);
    open(&mut app);
    key(&mut app, KeyCode::Enter, false);
    frames(&mut app, 60);
    assert!(done(&app) && sim(&app).lapse().is_none());
    assert_eq!((clock(&app).scale, wishes(&app).len()), (TimeScale::X1, 1));
    tap(&mut app, KeyCode::KeyJ);
    let took = wait_for(&mut app, |app| desk(app).serving.is_none());
    assert!(took < 15, "{took} Bilder");
}

/// Im Beobachter fehlen Kasten und Tasten: Dort kassiert es automatisch, statt dass die
/// erste Bezahlung nie endet.
#[test]
fn beobachter_kassiert_automatisch() {
    let (mut app, _) = shop(None);
    take_over(&mut app);
    tap(&mut app, KeyCode::Tab);
    let from = wishes(&app).len();
    wait_for(&mut app, |app| desk(app).serving.is_some());
    frames(&mut app, 3);
    assert_eq!(wishes(&app)[from..], [Intent::AutomateInteraction]);
    let customer = sim(&app).player_till().unwrap().customer.unwrap();
    assert!(!customer.active && customer.ends_at <= customer.since + customer.ticks.1);
    assert_eq!(desk(&app).last.as_deref(), Some("Automatisch kassiert"));
}

/// Ist die Kundschaft weg, bevor er fertig war, steht das da.
#[test]
fn kundschaft_gegangen() {
    let (mut app, _) = shop(None);
    take_over(&mut app);
    let content = app.world().resource::<Content>();
    let line = Line {
        name: "Imbiss".into(),
        price: Money(300),
    };
    let mut desk = Desk::serving_for_test(Sale::new(vec![line], 1));
    desk.sync(sim(&app), &content.registry);
    assert!(desk.serving.is_none());
    assert_eq!(desk.last.as_deref(), Some(till_text::GONE));
}

/// Wer wartet, darf vorspulen: Es hält bei 1×, sobald jemand bezahlt, und ein offenes
/// Postfach geht zu.
#[test]
fn warten_an_der_kasse() {
    let (mut app, _) = shop(None);
    take_over(&mut app);
    tap(&mut app, KeyCode::Digit3);
    assert_eq!(clock(&app).scale, TimeScale::X20);
    wait_for(&mut app, |app| sim(app).lapse().is_none());
    assert_eq!(sim(&app).last_halt().unwrap().reason, HaltReason::Customer);
    app.update();
    assert!(clock(&app).scale == TimeScale::X1 && desk(&app).busy());
    let resting = app.world().resource::<Resting>();
    assert_eq!(resting.line.as_deref(), Some("Kundschaft an der Kasse"));
    assert_eq!(PIECES[sale(&app).pick], 100);
    // Steht schon der Nächste an, kommt auch er noch dran.
    while desk(&app).busy() {
        tap(&mut app, KeyCode::KeyK);
        wait_for(&mut app, |app| desk(app).serving.is_none());
        frames(&mut app, 10);
    }
    tap(&mut app, KeyCode::KeyP);
    assert!(app.world().resource::<Post>().open);
    next_customer(&mut app);
    assert!(!app.world().resource::<Post>().open);
    // Selbst geöffnet behält es seine Tasten.
    tap(&mut app, KeyCode::KeyP);
    let step = sale(&app).step;
    tap(&mut app, KeyCode::Enter);
    assert_eq!(sale(&app).step, step);
}
