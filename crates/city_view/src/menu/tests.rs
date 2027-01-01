//! Das Menü mit den Tasten, im ganzen Spiel ohne Bild.

use super::*;
use crate::intent_log::LogEntry;
use crate::player::tests::{frames, key, tap};
use crate::reload::tests::{program, sim};
use crate::saves::tests::TempDir;
use bevy::input::ButtonState;
use bevy::input::keyboard::Key;
use city_core::TimeScale;

fn menu(app: &App) -> &Menu {
    app.world().resource()
}

fn clock(app: &App) -> &Clockwork {
    app.world().resource()
}

/// Tippt Zeichen, wie eine Tastatur sie schickt. Die Taste selbst ist dabei `E`, das im Spiel
/// etwas täte.
pub(crate) fn write(app: &mut App, text: &str) {
    for c in text.chars() {
        for state in [ButtonState::Pressed, ButtonState::Released] {
            let written = c.to_string();
            app.world_mut().write_message(KeyboardInput {
                key_code: KeyCode::KeyE,
                logical_key: Key::Character(written.as_str().into()),
                state,
                text: Some(written.into()),
                repeat: false,
                window: Entity::PLACEHOLDER,
            });
        }
        app.update();
    }
}

/// Beginnt aus dem Startmenü ein neues Spiel.
pub(crate) fn begin(app: &mut App, name: &str) {
    // Mit Ständen steht „Fortsetzen“ zuerst.
    let row = menu(app).items().iter().position(|i| *i == Item::New);
    for _ in 0..row.unwrap() {
        tap(app, KeyCode::ArrowDown);
    }
    tap(app, KeyCode::Enter);
    assert_eq!(menu(app).page, Some(Page::Name));
    write(app, name);
    tap(app, KeyCode::Enter);
    assert!(menu(app).page.is_none(), "{:?}", menu(app).message);
}

/// Ganz mit der Tastatur: Startmenü, Name mit Korrektur, spielen, Menü, zurück. Bis zum neuen
/// Spiel vergeht keine Zeit, und das Tippen bedient nichts dahinter.
#[test]
fn neues_spiel_mit_den_tasten() {
    let dir = TempDir::new("menu-neu");
    let mut app = program(&dir.0);
    frames(&mut app, 30);
    let at = sim(&app).now();
    assert_eq!(
        menu(&app).items(),
        [Item::New, Item::Quit],
        "noch kein Stand"
    );
    assert!(clock(&app).paused);
    // Zurück geht es hier nicht.
    tap(&mut app, KeyCode::Escape);
    tap(&mut app, KeyCode::ArrowUp);
    assert_eq!((menu(&app).page, menu(&app).row), (Some(Page::Home), 0));
    tap(&mut app, KeyCode::Enter);
    write(&mut app, "  Jörk");
    tap(&mut app, KeyCode::Backspace);
    write(&mut app, "g");
    // Diese täten im Spiel etwas.
    for code in [
        KeyCode::KeyP,
        KeyCode::KeyR,
        KeyCode::Tab,
        KeyCode::Space,
        MENU,
    ] {
        tap(&mut app, code);
    }
    assert_eq!(menu(&app).typed, "  Jörg");
    assert!(clock(&app).paused && sim(&app).now() == at);
    tap(&mut app, KeyCode::Escape);
    assert_eq!(menu(&app).page, Some(Page::Home));
    begin(&mut app, "  Jörg ");
    assert_eq!(menu(&app).playing.as_ref().unwrap().name, "Jörg");
    frames(&mut app, 60);
    assert!(!clock(&app).paused && sim(&app).now() > at, "es läuft");
    assert!(clock(&app).acts.is_empty());

    tap(&mut app, MENU);
    let stopped = sim(&app).now();
    frames(&mut app, 60);
    assert!(clock(&app).paused && sim(&app).now() == stopped);
    let playing = menu(&app).playing.clone().unwrap();
    assert_eq!((playing.now, playing.saved), (stopped, None));
    tap(&mut app, KeyCode::Escape);
    frames(&mut app, 60);
    assert!(sim(&app).now() > stopped);
    // Eine Pause von vorher bleibt.
    tap(&mut app, KeyCode::Space);
    tap(&mut app, MENU);
    tap(&mut app, KeyCode::Enter);
    assert!(menu(&app).page.is_none() && clock(&app).paused);
}

/// Eine gehaltene Taste wirkt weder im Menü noch danach als neuer Druck, und das Menü sendet
/// der Simulation nichts.
#[test]
fn gehaltene_tasten() {
    let dir = TempDir::new("menu-tasten");
    let mut app = program(&dir.0);
    begin(&mut app, "Anna");
    frames(&mut app, 30);
    key(&mut app, KeyCode::KeyW, true);
    frames(&mut app, 5);
    let sent = |app: &App| {
        let entries = clock(app).log.entries.iter();
        entries
            .filter(|e| matches!(e, LogEntry::Intent(..)))
            .count()
    };
    let before = sent(&app);
    tap(&mut app, MENU);
    // Wiederholung der Tastatur.
    key(&mut app, KeyCode::KeyW, true);
    frames(&mut app, 5);
    tap(&mut app, KeyCode::ArrowDown);
    tap(&mut app, KeyCode::Escape);
    let keys = app.world().resource::<ButtonInput<KeyCode>>();
    assert!(keys.pressed(KeyCode::KeyW) && !keys.just_pressed(KeyCode::KeyW));
    assert!(!keys.pressed(MENU) && !keys.pressed(KeyCode::Escape));
    assert_eq!((sent(&app), clock(&app).scale), (before, TimeScale::X1));
    assert!(
        app.world().resource::<Player>().input.wish != Vec3::ZERO,
        "geht weiter"
    );
}

/// Gehaltene Pfeile laufen weiter, am Ende der Liste bleiben sie stehen.
#[test]
fn pfeile() {
    let registry = crate::walk_tests::registry();
    let mut menu = Menu::sample(MenuShot::Load, &registry);
    let press = |key, repeat| Press {
        key,
        repeat,
        text: None,
    };
    for want in [1, 2, 3, 4, 4, 4] {
        assert!(!menu.press(&press(KeyCode::ArrowDown, want > 1)));
        assert_eq!(menu.row, want);
    }
    // Eine gehaltene Eingabe wählt nichts.
    menu.press(&press(KeyCode::Enter, true));
    assert_eq!(menu.wish, None);
    menu.press(&press(KeyCode::Enter, false));
    let want = PathBuf::from("jo-1").join("autosave_1.kalt");
    assert_eq!(menu.wish.take(), Some(Wish::Load(want)));
    // Ein unlesbarer Stand bleibt liegen und sagt, warum.
    menu.press(&press(KeyCode::ArrowUp, false));
    menu.press(&press(KeyCode::Enter, false));
    assert_eq!(menu.wish, None);
    assert_eq!(menu.message.as_ref().unwrap().tone, Tone::Alarm);
}

/// Der Name hat eine Höchstlänge, und Steuerzeichen kommen nicht hinein.
#[test]
fn name() {
    let mut menu = Menu::start();
    menu.turn_to(Page::Name);
    let mut write = |text: &str| {
        menu.press(&Press {
            key: KeyCode::KeyX,
            repeat: false,
            text: Some(text.to_owned()),
        });
        menu.typed.clone()
    };
    assert_eq!(write("\r\u{8}a\u{1b}"), "a");
    assert_eq!(write("´e"), "a´e", "zwei Zeichen auf einmal");
    assert_eq!(write(&"ö".repeat(40)).chars().count(), NAME_CHARS);
    menu.typed = "   ".into();
    let enter = Press {
        key: KeyCode::NumpadEnter,
        repeat: false,
        text: Some("\r".into()),
    };
    menu.press(&enter);
    assert_eq!(menu.wish, Some(Wish::New(UNNAMED.to_owned())));
}

/// `Esc` schließt erst, was offen ist, eins je Druck, und der Zeiger bleibt dabei gefangen. Dann
/// kommt das Menü, das ihn freigibt. Was er tut, läuft danach weiter.
#[test]
fn esc_erst_der_kasten_dann_das_menue() {
    let dir = TempDir::new("menu-esc");
    let mut app = program(&dir.0);
    begin(&mut app, "Anna");
    frames(&mut app, 30);
    let caught = |app: &mut App| {
        let mut player = app.world_mut().resource_mut::<Player>();
        let was = player.capture_pointer(true);
        player.capture_pointer(was);
        was
    };
    let open = |app: &App| {
        let world = app.world();
        [
            world.resource::<crate::post::Post>().open,
            world.resource::<crate::lapse::Resting>().panel.is_some(),
            world.resource::<crate::carry::Bag>().open,
        ]
    };
    assert!(caught(&mut app));
    tap(&mut app, KeyCode::KeyI);
    tap(&mut app, KeyCode::KeyP);
    assert_eq!(open(&app), [true, false, true]);
    tap(&mut app, KeyCode::Escape);
    assert_eq!(open(&app), [false, false, true]);
    tap(&mut app, KeyCode::KeyR);
    assert_eq!(open(&app), [false, true, true]);
    tap(&mut app, KeyCode::Escape);
    assert_eq!(open(&app), [false, false, true]);
    tap(&mut app, KeyCode::Escape);
    assert_eq!(open(&app), [false; 3]);
    assert!(menu(&app).page.is_none() && !clock(&app).paused && caught(&mut app));

    tap(&mut app, KeyCode::Escape);
    assert_eq!(menu(&app).page, Some(Page::Home));
    assert!(clock(&app).paused && !caught(&mut app), "die Maus ist frei");
    tap(&mut app, KeyCode::Escape);
    frames(&mut app, 3);
    assert!(menu(&app).page.is_none() && !clock(&app).paused && caught(&mut app));
}
