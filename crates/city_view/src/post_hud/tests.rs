//! Die Knoten des Postfachs im laufenden Spiel, ohne zu zeichnen.

use super::*;
use crate::act::ActPlugin;
use crate::act_hud::{self, ActHudPlugin};
use crate::act_text;
use crate::aim;
use crate::bridge::Clockwork;
use crate::compass;
use crate::doors::tests::player_app_with;
use crate::hud::HudBoxes;
use crate::player::tests::{frames, tap};
use crate::post::PostPlugin;
use city_sim::object_id;

/// Das Spiel mit Anzeige und Postfach, der Spieler zu Fuß.
fn living() -> App {
    let mut app = player_app_with(|app| {
        app.add_plugins((ActPlugin, ActHudPlugin, PostPlugin, PostHudPlugin))
            .add_systems(Startup, (act_hud::spawn, spawn).chain().after(aim::spawn));
    });
    tap(&mut app, KeyCode::Tab);
    app
}

fn fail(app: &mut App, key: &str) {
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    assert!(sim.fail_object_for_test(object_id("mini", key)));
}

fn node<T: Component>(app: &mut App) -> (Entity, Node) {
    let mut found = app.world_mut().query_filtered::<(Entity, &Node), With<T>>();
    let (entity, node) = found.single(app.world()).unwrap();
    (entity, node.clone())
}

fn text<T: Component>(app: &mut App) -> Option<String> {
    let mut found = app.world_mut().query_filtered::<(&Text, &Node), With<T>>();
    let (text, node) = found.single(app.world()).unwrap();
    (node.display != Display::None).then(|| text.0.clone())
}

fn open(app: &mut App) -> bool {
    let mut found = app
        .world_mut()
        .query_filtered::<&Visibility, With<PostBox>>();
    *found.single(app.world()).unwrap() != Visibility::Hidden
}

/// Sichtbare Zeilen eines Abschnitts mit Farbe.
fn lines(app: &mut App, of: Section) -> Vec<(String, Color)> {
    let mut found = app
        .world_mut()
        .query::<(&PostLine, &Text, &TextColor, &Node)>();
    let mut all: Vec<_> = found
        .iter(app.world())
        .filter(|(at, _, _, node)| at.0 == of && node.display != Display::None)
        .map(|(at, text, color, _)| (at.1, (text.0.clone(), color.0)))
        .collect();
    all.sort_by_key(|l| l.0);
    all.into_iter().map(|l| l.1).collect()
}

/// Der Kasten zeigt Miete, Mängel, Nachrichten und Einzelheiten zur Wahl, nur zu Fuß und
/// nur, solange er offen ist.
#[test]
fn kasten_zeigt_das_postfach() {
    let mut app = living();
    assert!(!open(&mut app));
    fail(&mut app, "a_flat_2_radiator");
    tap(&mut app, KeyCode::KeyP);
    assert!(open(&mut app));
    let rent = lines(&mut app, Section::Rent);
    assert_eq!(rent.len(), 1);
    assert_eq!(rent[0].0, "Nächste Miete 124,25 € · Mo 08:00, in 7 Tagen");
    assert_eq!(
        lines(&mut app, Section::Defects)[1],
        ("> Heizkörper · nicht gemeldet".to_owned(), NOTICE)
    );
    let news = lines(&mut app, Section::Messages);
    assert_eq!(news.len(), 2);
    assert!(news[1].0.starts_with(" • heute ") && news[1].0.ends_with("Heizkörper ist kaputt"));
    assert_eq!(news[1].1, NOTICE);
    let detail = text::<DetailText>(&mut app).unwrap();
    assert!(detail.ends_with("nicht gemeldet."), "{detail}");
    assert!(
        text::<KeysText>(&mut app)
            .unwrap()
            .contains("Eingabe meldet")
    );
    tap(&mut app, KeyCode::Enter);
    frames(&mut app, 5);
    assert_eq!(
        lines(&mut app, Section::Defects)[1],
        ("> Heizkörper · gemeldet".to_owned(), FREE)
    );
    assert!(!text::<KeysText>(&mut app).unwrap().contains("Eingabe"));
    tap(&mut app, KeyCode::ArrowDown);
    assert!(lines(&mut app, Section::Messages)[1].0.starts_with(">•"));
    assert_eq!(text::<DetailText>(&mut app).unwrap(), "Schon gemeldet.");
    tap(&mut app, KeyCode::KeyP);
    assert!(!open(&mut app));
    tap(&mut app, KeyCode::KeyP);
    let news = lines(&mut app, Section::Messages);
    assert_eq!(news[1].1, FREE, "gelesen und gewählt");
    // Ein Bild des Beobachters zeigt ihn nicht, auch wenn er offen bleibt.
    app.world_mut().resource_mut::<Clockwork>().held = true;
    app.insert_resource(ViewMode::Observer);
    app.update();
    assert!(app.world().resource::<Post>().open && !open(&mut app));
    app.insert_resource(ViewMode::FirstPerson);
    app.update();
    assert!(open(&mut app));
    app.world_mut().resource_mut::<Clockwork>().held = false;
    // Nach der Räumung fehlt der Abschnitt samt seiner Lücke.
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    let id = sim.player().unwrap();
    assert!(sim.despawn_agent(id));
    frames(&mut app, 2);
    let mut sections = app.world_mut().query::<(&Section, &Node)>();
    for (section, node) in sections.iter(app.world()) {
        let gone = node.display == Display::None;
        assert_eq!(gone, *section == Section::Defects, "{section:?}");
    }
}

/// Die Zahl der ungelesenen Nachrichten steht als Letztes unter der Uhr, im Beobachter ohne
/// Taste, und bleibt nach der Räumung.
#[test]
fn ungelesenes_unter_der_uhr() {
    let mut app = living();
    assert_eq!(text::<UnreadLine>(&mut app), None);
    fail(&mut app, "a_flat_2_radiator");
    fail(&mut app, "a_flat_2_faucet");
    app.update();
    let line = |app: &mut App| text::<UnreadLine>(app);
    assert_eq!(line(&mut app).unwrap(), "2 neue Nachrichten · P");
    let mut clocks = app
        .world_mut()
        .query_filtered::<&ChildOf, With<ClockText>>();
    let column = clocks.single(app.world()).unwrap().0;
    let children = app.world().get::<Children>(column).unwrap();
    let last = *children.last().unwrap();
    assert_eq!(node::<UnreadLine>(&mut app).0, last);
    tap(&mut app, KeyCode::Tab);
    assert_eq!(line(&mut app).unwrap(), "2 neue Nachrichten");
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    let id = sim.player().unwrap();
    assert!(sim.despawn_agent(id));
    tap(&mut app, KeyCode::Tab);
    assert_eq!(line(&mut app).unwrap(), "2 neue Nachrichten · P");
    tap(&mut app, KeyCode::KeyP);
    tap(&mut app, KeyCode::KeyP);
    assert_eq!(line(&mut app), None, "gelesen");
}

/// Die Einblendung steht in der Spalte unter dem Kompass, im Beobachter ohne die Taste.
#[test]
fn einblendung_unter_dem_kompass() {
    let mut app = living();
    let shown = |app: &mut App| node::<ToastBox>(app).1.display != Display::None;
    assert!(!shown(&mut app));
    fail(&mut app, "a_flat_2_radiator");
    app.update();
    assert!(shown(&mut app));
    let frame = node::<ToastBox>(&mut app).0;
    let parent = app.world().get::<ChildOf>(frame).unwrap().0;
    assert!(app.world().get::<TopColumn>(parent).is_some());
    assert_eq!(text::<ToastHeading>(&mut app).unwrap(), "Neue Nachricht");
    let titles = |app: &mut App| {
        let mut found = app
            .world_mut()
            .query::<(&ToastTitle, &Text, &TextColor, &Node)>();
        let mut all: Vec<_> = found
            .iter(app.world())
            .filter(|t| t.3.display != Display::None)
            .map(|t| (t.0.0, t.1.0.clone(), t.2.0))
            .collect();
        all.sort_by_key(|t| t.0);
        all
    };
    let one = (0, "Heizkörper ist kaputt".to_owned(), NOTICE);
    assert_eq!(titles(&mut app), [one]);
    assert_eq!(text::<ToastKey>(&mut app).unwrap(), TOAST_KEY);
    tap(&mut app, KeyCode::Tab);
    assert_eq!(text::<ToastKey>(&mut app), None);
    fail(&mut app, "a_flat_2_faucet");
    app.update();
    assert_eq!(titles(&mut app).len(), 2);
    frames(&mut app, 61 * 6);
    assert!(!shown(&mut app));
}

/// Schilder weichen dem offenen Kasten und der Einblendung aus, geschlossen keinem.
#[test]
fn schilder_weichen_dem_postfach() {
    // Layout und Vererbung der Sichtbarkeit fehlen hier: Beide Knoten bekommen von Hand, was
    // Bevy aus ihrem Zustand macht.
    fn boxes(app: &mut App) -> Vec<Rect> {
        let toast = node::<ToastBox>(app);
        let shown = toast.1.display != Display::None;
        let sizes = [
            (node::<PostBox>(app).0, open(app), POST_WIDTH),
            (toast.0, true, if shown { 200.0 } else { 0.0 }),
        ];
        for (entity, visible, width) in sizes {
            let mut node = app.world_mut().entity_mut(entity);
            node.insert(if visible {
                InheritedVisibility::VISIBLE
            } else {
                InheritedVisibility::HIDDEN
            });
            node.get_mut::<ComputedNode>().unwrap().size = Vec2::splat(width);
        }
        let world = app.world_mut();
        world.run_system_cached(act_hud::collect_boxes).unwrap();
        world.resource::<HudBoxes>().0.clone()
    }
    let widths = |app: &mut App| boxes(app).iter().map(Rect::width).collect::<Vec<_>>();
    let mut app = living();
    assert_eq!(widths(&mut app), [0.0; 0]);
    fail(&mut app, "a_flat_2_radiator");
    app.update();
    assert_eq!(widths(&mut app), [200.0]);
    tap(&mut app, KeyCode::KeyP);
    assert_eq!(widths(&mut app), [POST_WIDTH]);
    tap(&mut app, KeyCode::KeyP);
    assert_eq!(widths(&mut app), [0.0; 0]);
}

/// Rechnung zur Aufteilung bei geschlossener Tastenliste, in logischen Pixeln: Der Kasten
/// lässt das Fadenkreuz frei, in Fenstern ab 1008 Pixeln Breite auch den Platz unter dem
/// Kompass und ab 1280 das breiteste Angebot, und unten bleibt Platz für den Bewohner im Blick.
#[test]
fn kasten_neben_der_mitte() {
    let line = |size: f32| LINE_HEIGHT * size;
    for width in [800.0, 1008.0, 1280.0, 1440.0] {
        let (middle, left) = (width / 2.0, width - MARGIN - POST_WIDTH);
        assert!(middle + 4.0 < left, "{width}: Fadenkreuz");
        // Kompass, Hinweis und Einblendung sind gleich breit; oben links stehen höchstens
        // `PURSE_CHARS` Zeichen.
        let column = middle + compass::WIDTH / 2.0;
        assert_eq!(column <= left, width >= 1008.0, "{width}: Kompass");
        let chars = act_text::PURSE_CHARS as f32;
        let status = MARGIN + 16.0 + chars * 0.602 * LABEL_SIZE;
        assert!(status < left && status <= middle - compass::WIDTH / 2.0);
        // Am Kühlschrank ist das Angebot am breitesten, 57 Zeichen.
        let offer = middle + (57.0 * 0.602 * LABEL_SIZE + 16.0) / 2.0;
        assert_eq!(offer <= left, width >= 1280.0, "{width}: Angebot {offer}");
    }
    for height in [530.0, 720.0, 900.0] {
        assert!(TOP_COLUMN + POST_HEIGHT <= height - 100.0, "{height}");
        // Hinweis in zwei Zeilen, darunter die vollste Einblendung; in niedrigen Fenstern
        // reicht sie in den Platz der Meldung, aber nicht ans Fadenkreuz.
        let hint = 2.0 * line(TEXT_SIZE) + 8.0 + 4.0;
        let lines = (TOAST_TITLES + 1) as f32;
        let toast = line(TEXT_SIZE) + lines * line(LABEL_SIZE) + 8.0;
        assert!(TOP_COLUMN + hint + toast < height / 2.0 - 4.0, "{height}");
    }
}
