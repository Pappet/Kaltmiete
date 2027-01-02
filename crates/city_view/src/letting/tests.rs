//! Die Vermietung mit den Tasten des Spiels: Haus C gehört dem Spieler.

use super::*;
use crate::act::tests::{clock, note, pace, playing_scenario, record_path, replayed, sim};
use crate::args::{Args, PlayerChoice};
use crate::carry::Bag;
use crate::intent_log::LogEntry;
use crate::player::Player;
use crate::player::tests::{frames, key, tap};
use city_content::ScenarioDef;
use city_core::{RepairBy, SimTime, TimeScale};
use city_sim::object_id;
use std::path::Path;

const C3: &str = "mini/c_flat_3";

fn args() -> Args {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    Args {
        scenario: Some(root.join("scenarios/vermietung_29_tage.ron")),
        player: PlayerChoice::Scenario,
        ..Args::default()
    }
}

fn sim_mut(app: &mut App) -> &mut SimWorld {
    &mut app.world_mut().resource_mut::<Sim>().into_inner().0
}

fn lettings(app: &App) -> &Lettings {
    app.world().resource()
}

fn waiting(app: &App) -> Vec<u32> {
    let all = sim(app).player_applicants().into_iter();
    all.filter(|a| a.moves_in_at.is_none())
        .map(|a| a.number)
        .collect()
}

/// Was die Ansicht zur Vermietung gesendet hat.
fn wishes(app: &App) -> Vec<Intent> {
    let entries = clock(app).log.entries.iter();
    let ours = entries.filter_map(|e| match e {
        LogEntry::Intent(
            _,
            i @ (Intent::AdvertiseFlat { .. } | Intent::AnswerApplicant { .. }),
        ) => Some(i.clone()),
        _ => None,
    });
    ours.collect()
}

/// Dienstag 10:00 im Maklerbüro, noch ohne Haus.
fn office(path: Option<&Path>) -> App {
    let args = args();
    let scenario = ScenarioDef::load(args.scenario.as_ref().unwrap()).unwrap();
    playing_scenario(&args, scenario, 60.0, SimTime::at(1, 10, 0), path)
}

/// Schickt einen Wunsch über den Takt, wie ihn eine Taste schickte.
fn wish(app: &mut App, intent: Intent) {
    app.world_mut()
        .resource_mut::<Clockwork>()
        .acts
        .push(intent);
    frames(app, 10);
}

fn purchase() -> Intent {
    Intent::ChooseInteraction {
        object: object_id("mini", "agency_board"),
        interaction: "estate.buy_house".into(),
    }
}

fn buy(app: &mut App) {
    wish(app, purchase());
    let until = sim(app).now() + SimTime::TICKS_PER_HOUR;
    skip(app, until);
    assert!(sim(app).player_house().is_some(), "das Haus ist gekauft");
}

/// Rechnet bis `to` vor, im Zeitraffer: Bei 1× gingen alle in seiner Nähe echte Wege, und jeder
/// Tag kostete Sekunden.
fn skip(app: &mut App, to: SimTime) {
    pace(app, TimeScale::X120);
    sim_mut(app).run_until(to, true);
    pace(app, TimeScale::X1);
}

/// Haus C, C3 inseriert, und `days` Tage Bewerber gesammelt.
fn landlord(days: u64) -> App {
    let mut app = office(None);
    buy(&mut app);
    if days > 0 {
        tap(&mut app, KeyCode::KeyM);
        tap(&mut app, KeyCode::Enter);
        frames(&mut app, 10);
        tap(&mut app, KeyCode::KeyM);
        skip(&mut app, SimTime::at(1 + days, 11, 0));
    }
    app
}

/// Ohne Haus sagt `M` warum, mit Haus öffnet es auf der freien Wohnung. Eingabe inseriert, ein
/// zweites nimmt das Inserat wieder weg, solange niemand wartet.
#[test]
fn inserieren_mit_den_tasten() {
    let mut app = office(None);
    tap(&mut app, KeyCode::KeyM);
    assert!(!lettings(&app).open);
    assert_eq!(note(&app), NO_HOUSE);
    buy(&mut app);
    tap(&mut app, KeyCode::Enter);
    frames(&mut app, 10);
    assert_eq!(wishes(&app), [], "zu ist zu");

    tap(&mut app, KeyCode::KeyM);
    assert!(lettings(&app).open);
    assert_eq!(lettings(&app).pick, Some(Pick::Flat(C3.into())));
    for on in [true, false, true] {
        tap(&mut app, KeyCode::Enter);
        frames(&mut app, 10);
        let unit = C3.to_owned();
        assert_eq!(
            wishes(&app).last(),
            Some(&Intent::AdvertiseFlat { unit, on })
        );
        let flats = sim(&app).player_flats();
        let flat = flats.iter().find(|f| f.unit == C3).unwrap();
        assert_eq!(flat.listing.is_some(), on);
        assert!(note(&app).contains("inseriert"), "{}", note(&app));
    }
    tap(&mut app, KeyCode::KeyM);
    assert!(!lettings(&app).open);
}

/// Eingabe fragt nur, auch zehnmal. Erst `J` sagt zu, und danach steht der Einzug fest.
#[test]
fn zusage_nur_mit_ja() {
    let mut app = landlord(2);
    let before = wishes(&app).len();
    let all = waiting(&app);
    assert!(all.len() >= 2, "{all:?}");
    tap(&mut app, KeyCode::KeyM);
    let Some(Pick::Applicant(first)) = lettings(&app).pick else {
        panic!("öffnet auf dem ersten Bewerber");
    };
    // `J` ohne Frage tut nichts.
    tap(&mut app, KeyCode::KeyJ);
    for _ in 0..10 {
        tap(&mut app, KeyCode::Enter);
    }
    tap(&mut app, KeyCode::Delete);
    frames(&mut app, 10);
    assert_eq!(lettings(&app).ask, Some(Ask::Promise(first)));
    assert_eq!(wishes(&app).len(), before);
    // Ein Pfeil nimmt die Frage zurück und blättert noch nicht.
    tap(&mut app, KeyCode::ArrowDown);
    assert_eq!(lettings(&app).ask, None);
    assert_eq!(lettings(&app).pick, Some(Pick::Applicant(first)));
    tap(&mut app, KeyCode::KeyJ);
    frames(&mut app, 10);
    assert_eq!(wishes(&app).len(), before, "ohne Frage kein Ja");

    tap(&mut app, KeyCode::Enter);
    tap(&mut app, KeyCode::KeyJ);
    frames(&mut app, 10);
    let answer = Intent::AnswerApplicant {
        applicant: first,
        accept: true,
    };
    assert_eq!(wishes(&app)[before..], [answer]);
    assert!(
        note(&app).starts_with("Zusage verschickt"),
        "{}",
        note(&app)
    );
    assert!(waiting(&app).is_empty());
    // Gewählt bleibt, wem er zugesagt hat; zu tun gibt es nichts mehr.
    let book = lettings(&app).book(sim(&app));
    assert_eq!(book.pick, Some(Pick::Applicant(first)));
    assert!(book.applicants[0].moves_in_at.is_some());
    assert!(book.answerable().is_none());
    for code in [KeyCode::Enter, KeyCode::Delete, KeyCode::KeyJ] {
        tap(&mut app, code);
    }
    assert_eq!(lettings(&app).ask, None);
}

/// `Entf` und `J` sagen ab, der Nächste rückt nach. Ein Inserat mit Bewerbern geht auch nur mit
/// `J` weg.
#[test]
fn absagen_und_zurueckziehen() {
    let mut app = landlord(2);
    let all = waiting(&app);
    tap(&mut app, KeyCode::KeyM);
    tap(&mut app, KeyCode::Delete);
    tap(&mut app, KeyCode::KeyJ);
    frames(&mut app, 10);
    assert_eq!(waiting(&app), all[1..]);
    assert_eq!(lettings(&app).pick, Some(Pick::Applicant(all[1])));
    assert_eq!(note(&app), "Absage verschickt");

    tap(&mut app, KeyCode::ArrowUp);
    assert_eq!(lettings(&app).pick, Some(Pick::Flat(C3.into())));
    tap(&mut app, KeyCode::Enter);
    frames(&mut app, 10);
    assert_eq!(lettings(&app).ask, Some(Ask::Withdraw(C3.into())));
    assert_eq!(waiting(&app), all[1..], "erst die Frage");
    tap(&mut app, KeyCode::KeyJ);
    frames(&mut app, 10);
    assert!(waiting(&app).is_empty());
}

/// Wer nicht zahlen kann, bekommt keine Frage, sondern einen Grund.
#[test]
fn zu_wenig_erspartes() {
    let mut app = landlord(1);
    // Der Zufall liefert nicht an jedem Tag so jemanden.
    for day in 2..30 {
        if sim(&app).player_applicants().iter().any(|a| !a.can_pay) {
            break;
        }
        skip(&mut app, SimTime::at(day, 11, 0));
    }
    let all = sim(&app).player_applicants();
    let poor = all.iter().find(|a| !a.can_pay).expect("einer ohne Geld");
    frames(&mut app, 3);
    tap(&mut app, KeyCode::KeyM);
    while lettings(&app).pick != Some(Pick::Applicant(poor.number)) {
        tap(&mut app, KeyCode::ArrowDown);
    }
    tap(&mut app, KeyCode::Enter);
    assert_eq!(lettings(&app).ask, None);
    assert!(note(&app).contains("456,00 €"), "{}", note(&app));
    // Absagen geht.
    tap(&mut app, KeyCode::Backspace);
    assert_eq!(lettings(&app).ask, Some(Ask::Refuse(poor.number)));
}

/// In der Pause lässt sich vergleichen und fragen. `J` sagt, warum nichts hinausgeht, und die
/// Frage bleibt stehen, bis es weitergeht.
#[test]
fn pause_haelt_die_antwort_zurueck() {
    let mut app = landlord(2);
    let before = wishes(&app).len();
    tap(&mut app, KeyCode::Space);
    tap(&mut app, KeyCode::KeyM);
    tap(&mut app, KeyCode::ArrowDown);
    tap(&mut app, KeyCode::Delete);
    let ask = lettings(&app).ask.clone();
    assert!(ask.is_some());
    tap(&mut app, KeyCode::KeyJ);
    frames(&mut app, 10);
    assert_eq!((note(&app), &lettings(&app).ask), (PAUSED, &ask));
    assert_eq!(wishes(&app).len(), before);
    tap(&mut app, KeyCode::Space);
    tap(&mut app, KeyCode::KeyJ);
    frames(&mut app, 10);
    assert_eq!(wishes(&app).len(), before + 1);
}

/// Autopilot und Zeitraffer laufen weiter, während der Kasten offen ist, und die Antwort
/// beendet keinen von beiden.
#[test]
fn autopilot_und_zeitraffer() {
    let mut app = landlord(2);
    tap(&mut app, KeyCode::KeyO);
    frames(&mut app, 10);
    assert!(sim(&app).autopilot_since().is_some());
    let mut wish = app.world_mut().resource_mut::<Clockwork>();
    wish.request = Some(TimeScale::X5);
    frames(&mut app, 5);
    let scale = clock(&app).scale;
    assert_eq!(scale, TimeScale::X5);
    tap(&mut app, KeyCode::KeyM);
    tap(&mut app, KeyCode::Enter);
    tap(&mut app, KeyCode::KeyJ);
    frames(&mut app, 10);
    let all = sim(&app).player_applicants();
    assert!(all.len() == 1 && all[0].moves_in_at.is_some());
    assert!(
        note(&app).starts_with("Zusage verschickt"),
        "{}",
        note(&app)
    );
    assert!(sim(&app).autopilot_since().is_some());
    assert_eq!(clock(&app).scale, scale);
}

/// Springt der Bewerber ab, während die Frage steht, verfällt sie, und die Wahl rückt weiter.
#[test]
fn bewerber_springt_ab() {
    let mut app = landlord(1);
    while waiting(&app).is_empty() {
        let next = sim(&app).now() + SimTime::TICKS_PER_DAY;
        skip(&mut app, next);
    }
    frames(&mut app, 3);
    tap(&mut app, KeyCode::KeyM);
    tap(&mut app, KeyCode::Enter);
    let Some(Ask::Promise(gone)) = lettings(&app).ask else {
        panic!("die Frage steht");
    };
    let all = sim(&app).player_applicants();
    let until = all.iter().find(|a| a.number == gone).unwrap().until;
    skip(&mut app, until + 1);
    assert_eq!(lettings(&app).ask, None);
    assert_ne!(lettings(&app).pick, Some(Pick::Applicant(gone)));
    let before = wishes(&app).len();
    tap(&mut app, KeyCode::KeyJ);
    frames(&mut app, 5);
    assert_eq!(wishes(&app).len(), before);
}

/// Es ist höchstens ein Kasten offen, und der Beobachter hat keinen.
#[test]
fn nur_ein_kasten() {
    let mut app = landlord(0);
    let open = |app: &App| {
        let world = app.world();
        let rest = world.resource::<Resting>().panel.is_some();
        (world.resource::<Post>().open, rest, lettings(app).open)
    };
    tap(&mut app, KeyCode::KeyP);
    tap(&mut app, KeyCode::KeyM);
    assert_eq!(open(&app), (false, false, true));
    tap(&mut app, KeyCode::KeyP);
    assert_eq!(open(&app), (true, false, false));
    tap(&mut app, KeyCode::KeyM);
    tap(&mut app, KeyCode::KeyR);
    assert_eq!(open(&app), (false, true, false));
    tap(&mut app, KeyCode::KeyM);
    assert_eq!(open(&app), (false, false, true));
    // Gehen schließt ihn nicht, der Beobachter schon.
    key(&mut app, KeyCode::KeyW, true);
    frames(&mut app, 5);
    key(&mut app, KeyCode::KeyW, false);
    assert!(lettings(&app).open);
    tap(&mut app, KeyCode::Tab);
    frames(&mut app, 2);
    assert_eq!(open(&app), (false, false, false));
    tap(&mut app, KeyCode::KeyM);
    assert_eq!(open(&app), (false, false, false), "dort sind es die Möbel");
}

/// `Esc` nimmt erst die Frage zurück, dann schließt es den Kasten, dann die Tasche, und der Zeiger
/// bleibt gefangen. Zugesagt ist nichts. Erst danach gehört die Taste dem Menü oder dem Zeiger.
#[test]
fn esc_erst_die_frage_dann_der_kasten() {
    let mut app = landlord(2);
    let (before, all) = (wishes(&app).len(), waiting(&app));
    app.world_mut()
        .resource_mut::<Player>()
        .capture_pointer(true);
    let caught = |app: &mut App| {
        let mut player = app.world_mut().resource_mut::<Player>();
        let was = player.capture_pointer(true);
        player.capture_pointer(was);
        was
    };
    app.init_resource::<Bag>();
    app.world_mut().resource_mut::<Bag>().open = true;
    tap(&mut app, KeyCode::KeyM);
    tap(&mut app, KeyCode::Enter);
    let state = |app: &App| {
        let bag = app.world().resource::<Bag>().open;
        (lettings(app).ask.is_some(), lettings(app).open, bag)
    };
    assert_eq!(state(&app), (true, true, true));
    let pick = lettings(&app).pick.clone();
    tap(&mut app, KeyCode::Escape);
    assert_eq!(state(&app), (false, true, true));
    assert_eq!(lettings(&app).pick, pick, "die Wahl bleibt");
    tap(&mut app, KeyCode::KeyJ);
    tap(&mut app, KeyCode::Escape);
    assert_eq!(state(&app), (false, false, true));
    tap(&mut app, KeyCode::Escape);
    assert_eq!(state(&app), (false, false, false));
    assert!(caught(&mut app));
    tap(&mut app, KeyCode::Escape);
    assert!(!caught(&mut app), "jetzt ist nichts mehr offen");
    frames(&mut app, 10);
    assert_eq!((wishes(&app).len(), waiting(&app)), (before, all));
}

/// `J` heißt im Postfach „selbst reparieren“ und hier „ja“. Es gilt nur dem offenen Kasten, auch
/// wenn es für beide etwas zu tun gibt.
#[test]
fn j_gilt_nur_dem_offenen_kasten() {
    let mut app = landlord(2);
    // Die leere Wohnung meldet nichts (Notiz 0097), der Mieter von C1, sobald er es merkt.
    let broken = object_id("mini", "c_flat_1_radiator");
    assert!(sim_mut(&mut app).fail_object_for_test(broken));
    while sim(&app).player_house_defects().is_empty() {
        let until = sim(&app).now() + SimTime::TICKS_PER_HOUR;
        skip(&mut app, until);
    }
    frames(&mut app, 5);
    let all = waiting(&app);
    assert!(!all.is_empty());
    let decided = |app: &App| -> Vec<Intent> {
        let entries = clock(app).log.entries.iter();
        let repairs = entries.filter_map(|e| match e {
            LogEntry::Intent(_, i @ Intent::DecideRepair { .. }) => Some(i.clone()),
            _ => None,
        });
        repairs.collect()
    };
    let before = wishes(&app).len();

    // Die Frage steht, dann öffnet er das Postfach: `J` nimmt sich den Heizkörper vor.
    tap(&mut app, KeyCode::KeyM);
    tap(&mut app, KeyCode::Enter);
    assert!(lettings(&app).ask.is_some());
    tap(&mut app, KeyCode::KeyP);
    let mail = app.world().resource::<Post>().mail(sim(&app));
    assert_eq!(mail.repairable().map(|c| c.object), Some(broken));
    assert!(!lettings(&app).open && lettings(&app).ask.is_none());
    tap(&mut app, KeyCode::KeyJ);
    frames(&mut app, 10);
    let myself = [Intent::DecideRepair {
        object: broken,
        by: RepairBy::Myself,
    }];
    assert_eq!(decided(&app), myself);
    assert_eq!((wishes(&app).len(), waiting(&app)), (before, all));

    // Umgekehrt sagt `J` zu und entscheidet keine Reparatur.
    tap(&mut app, KeyCode::KeyM);
    assert!(!app.world().resource::<Post>().open);
    tap(&mut app, KeyCode::Enter);
    tap(&mut app, KeyCode::KeyJ);
    frames(&mut app, 10);
    assert_eq!(wishes(&app).len(), before + 1);
    assert_eq!(decided(&app), myself);
}

/// Geht das Haus zurück, während der Kasten samt Frage offen ist, ist er zu, und `M` sagt es.
#[test]
fn haus_weg_bei_offenem_kasten() {
    let mut app = landlord(2);
    tap(&mut app, KeyCode::KeyM);
    tap(&mut app, KeyCode::Enter);
    assert!(lettings(&app).ask.is_some());
    // Dasselbe Spiel ohne Haus, wie nach der Rückgabe.
    let mut other = office(None);
    let without = other.world_mut().remove_resource::<Sim>().unwrap();
    app.insert_resource(without);
    app.update();
    assert!(!lettings(&app).open && lettings(&app).ask.is_none());
    let before = wishes(&app).len();
    tap(&mut app, KeyCode::KeyJ);
    tap(&mut app, KeyCode::KeyM);
    assert_eq!(note(&app), NO_HOUSE);
    assert_eq!(wishes(&app).len(), before);
}

/// Was über die Tasten hinausging, spielt sich gleich nach.
#[test]
fn nachspielen_ohne_abweichung() {
    let path = record_path("vermietung");
    let mut app = office(Some(&path));
    // Ohne `run_until` daneben: Die Aufnahme kennt nur den Takt.
    wish(&mut app, purchase());
    pace(&mut app, TimeScale::X120);
    while sim(&app).player_house().is_none() {
        app.update();
    }
    pace(&mut app, TimeScale::X1);
    tap(&mut app, KeyCode::KeyM);
    tap(&mut app, KeyCode::Enter);
    frames(&mut app, 30);
    // Die Wünsche stehen in der Aufnahme, nicht mehr im Protokoll.
    let flats = sim(&app).player_flats();
    assert!(flats.iter().any(|f| f.listing.is_some()));
    let (report, _) = replayed(&mut app, &args(), &path);
    assert!(report.divergence.is_none(), "{report:?}");
}
