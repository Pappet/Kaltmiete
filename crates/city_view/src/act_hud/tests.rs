//! Die Knoten der Anzeige im laufenden Spiel, ohne zu zeichnen.

use super::*;
use crate::act::ActPlugin;
use crate::aim::{Aim, AimPlugin, AimedObject, Crosshair};
use crate::doors::tests::{drawn_app, player_app_with};
use crate::furniture::Furniture;
use crate::player::tests::{frames, key, tap};
use crate::player::{EYE_HEIGHT, Player};
use bevy::ecs::system::RunSystemOnce;
use city_graybox::Side;
use city_physics::prelude::walk::WalkState;
use city_sim::object_id;
use city_sim::player::{PlayerPhase, PlayerTask};

/// Das Spiel mit Anzeige, der Spieler zu Fuß in seiner Wohnung.
fn acting() -> App {
    let mut app = player_app_with(|app| {
        assert!(app.is_plugin_added::<AimPlugin>());
        app.add_plugins((ActPlugin, ActHudPlugin))
            .add_systems(Startup, spawn.after(aim::spawn));
    });
    tap(&mut app, KeyCode::Tab);
    app
}

/// Stellt ihn vor ein Möbel und sieht es an.
fn look(app: &mut App, object: &str) {
    let furn = &app.world().resource::<Furniture>().0;
    let b = furn.boxes.iter().find(|b| b.object == object).unwrap();
    let vec = |p: city_core::Vec3| Vec3::new(p.x, p.y, p.z);
    let (min, max) = (vec(b.min()), vec(b.max()));
    let out = match b.front {
        Side::North => Vec3::NEG_Z,
        Side::South => Vec3::Z,
        Side::West => Vec3::NEG_X,
        Side::East => Vec3::X,
    };
    let goal = (min + max) / 2.0 + out * (max - min) / 2.0;
    let foot = (goal + out * 0.7).with_y(0.0);
    let dir = goal - foot - Vec3::Y * EYE_HEIGHT;
    let mut player = app.world_mut().resource_mut::<Player>();
    (player.walk, player.prev) = (WalkState::at(foot), foot);
    player.yaw = (-dir.x).atan2(-dir.z).to_degrees();
    player.pitch = dir.y.atan2(dir.xz().length()).to_degrees();
    frames(app, 5);
    // Ohne Spieler nennt das Fadenkreuz nur den Typ.
    if let Some(aimed) = app.world().get_resource::<AimedObject>() {
        let object = object_id("mini", object);
        assert_eq!(aimed.0.map(|a| a.object), Some(object));
    }
}

/// Hinweis unter dem Fadenkreuz mit allen Zeilen; `None`, wenn er verborgen ist.
fn hint(app: &mut App) -> Option<String> {
    let mut hints = app
        .world_mut()
        .query_filtered::<(&Text, &Visibility, &Children), With<AimHint>>();
    let (name, vis, children) = hints.single(app.world()).unwrap();
    let mut text = name.0.clone();
    let mut lines: Vec<_> = children
        .iter()
        .filter_map(|c| {
            let line = app.world().get::<OfferLine>(c)?.0;
            Some((line, app.world().get::<TextSpan>(c)?.0.clone()))
        })
        .collect();
    assert_eq!(lines.len(), OFFER_LINES);
    assert!(lines.is_sorted_by_key(|l| l.0));
    text.extend(lines.drain(..).map(|l| l.1));
    (*vis != Visibility::Hidden).then_some(text)
}

fn text<T: Component>(app: &mut App) -> String {
    let mut found = app.world_mut().query_filtered::<&Text, With<T>>();
    found.single(app.world()).unwrap().0.clone()
}

fn visible<T: Component>(app: &mut App) -> bool {
    let mut found = app.world_mut().query_filtered::<&Visibility, With<T>>();
    *found.single(app.world()).unwrap() != Visibility::Hidden
}

fn node<T: Component>(app: &mut App) -> Node {
    let mut found = app.world_mut().query_filtered::<&Node, With<T>>();
    found.single(app.world()).unwrap().clone()
}

/// Name, dann jede Interaktion für ihn einmal, dann die Tasten. Was nur Personal darf,
/// fehlt, und nach einem Möbel bleibt keine Zeile stehen.
#[test]
fn hinweis_nennt_das_angebot() {
    let mut app = acting();
    look(&mut app, "a_flat_2_bed");
    assert_eq!(
        hint(&mut app).as_deref(),
        Some("Bett\n> Schlafen · 7–8 h\nE beginnen")
    );
    look(&mut app, "a_flat_2_stove");
    assert_eq!(
        hint(&mut app).as_deref(),
        Some("Herd\n> Kochen und essen · 15–30 min – keine Zutat da")
    );
    look(&mut app, "a_flat_2_fridge");
    let fridge = hint(&mut app).unwrap();
    assert_eq!(
        fridge,
        "Kühlschrank\n  Vorrat einräumen · 20–60 s – nichts zum Einräumen dabei\n\
         > Zutat aus dem Kühlschrank holen · 10–20 s\n\
         \u{20} Essen · 5–12 min – nichts zu essen dabei\nE beginnen · Q nächste"
    );
    let colors = |app: &mut App| {
        let mut spans = app.world_mut().query::<(&OfferLine, &TextColor)>();
        let mut all: Vec<_> = spans.iter(app.world()).map(|(l, c)| (l.0, c.0)).collect();
        all.sort_by_key(|l| l.0);
        all.into_iter().map(|l| l.1).collect::<Vec<_>>()
    };
    assert_eq!(colors(&mut app)[..4], [BLOCKED, PICKED, BLOCKED, FREE]);
    tap(&mut app, KeyCode::KeyQ);
    assert_eq!(colors(&mut app)[..4], [BLOCKED, FREE, BLOCKED_PICKED, FREE]);
    look(&mut app, "a_flat_2_bed");
    assert_eq!(hint(&mut app).unwrap().lines().count(), 3);
    // An der Theke bedient nur Personal.
    look(&mut app, "bakery_counter_1");
    let counter = hint(&mut app).unwrap();
    assert!(
        counter.starts_with("Bäckerei-Theke\n> Bezahlen an der Kasse"),
        "{counter}"
    );
    assert_eq!(counter.lines().count(), 2, "{counter}");
}

/// Von der Wahl bis zum Ende: Fortschritt mit Balken statt des Hinweises, „F bricht ab“
/// nur zu Fuß, danach die Meldung über dem Fadenkreuz.
#[test]
fn fortschritt_und_meldung() {
    let mut app = acting();
    look(&mut app, "a_flat_2_faucet");
    assert!(!visible::<ProgressBox>(&mut app) && !visible::<NoteText>(&mut app));
    key(&mut app, KeyCode::KeyE, true);
    app.update();
    assert_eq!(hint(&mut app), None, "ab dem Tastendruck");
    key(&mut app, KeyCode::KeyE, false);
    frames(&mut app, 3);
    assert!(visible::<ProgressBox>(&mut app));
    assert_eq!(hint(&mut app), None);
    let now = text::<ProgressText>(&mut app);
    assert!(now.contains(" · noch ") && now.ends_with("min"), "{now}");
    let fill = |app: &mut App| match node::<ProgressFill>(app).width {
        Val::Percent(p) => p,
        w => panic!("{w:?}"),
    };
    let before = fill(&mut app);
    frames(&mut app, 60);
    assert!(fill(&mut app) > before + 5.0);
    assert_eq!(node::<ProgressBar>(&mut app).display, Display::Flex);
    assert_eq!(node::<AbortHint>(&mut app).display, Display::Flex);
    tap(&mut app, KeyCode::Tab);
    assert!(visible::<ProgressBox>(&mut app), "auch im Beobachter");
    assert_eq!(node::<AbortHint>(&mut app).display, Display::None);
    tap(&mut app, KeyCode::Tab);
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 3);
    assert!(!visible::<ProgressBox>(&mut app));
    assert!(visible::<NoteText>(&mut app));
    assert!(text::<NoteText>(&mut app).starts_with("Abgebrochen: "));
    assert!(hint(&mut app).is_some());
    frames(&mut app, 60 * 4);
    assert!(!visible::<NoteText>(&mut app));
}

/// Dass Umsehen den Platz hält, steht nur dort, wo es stimmt: zu Fuß, bei 1× und ohne
/// Pause.
#[test]
fn umsehen_haelt_den_platz() {
    use city_core::TimeScale;
    let mut app = acting();
    let idle_at = app.world().resource::<Sim>().0.now() + 60;
    let queued = PlayerTask {
        object: object_id("mini", "kiosk_counter_1"),
        interaction: "checkout.pay".into(),
        phase: PlayerPhase::Queued { ahead: 0, idle_at },
    };
    app.world_mut().resource_mut::<Doing>().task = Some(queued);
    let mut shown = |mode: ViewMode, scale, paused| {
        app.insert_resource(mode);
        let mut clock = app.world_mut().resource_mut::<Clockwork>();
        (clock.scale, clock.paused) = (scale, paused);
        app.world_mut().run_system_once(show_progress).unwrap();
        let text = text::<ProgressText>(&mut app);
        assert!(text.contains("Platz verfällt in "), "{text}");
        text.ends_with(" – umsehen")
    };
    assert!(shown(ViewMode::FirstPerson, TimeScale::X1, false));
    assert!(!shown(ViewMode::Observer, TimeScale::X1, false));
    assert!(!shown(ViewMode::FirstPerson, TimeScale::X5, false));
    assert!(!shown(ViewMode::FirstPerson, TimeScale::X1, true));
}

/// Kasse und Bedürfnisse stehen in der Spalte mit der Uhr und sind mit dem Spieler weg.
#[test]
fn zeile_unter_der_uhr() {
    let mut app = acting();
    frames(&mut app, 5);
    let sim = &app.world().resource::<Sim>().0;
    let funds = sim.player_funds().unwrap();
    let line = text::<PlayerLine>(&mut app);
    assert!(
        line.starts_with(&format!("Kasse {funds}\nHunger ")),
        "{line}"
    );
    let mut lines = app
        .world_mut()
        .query_filtered::<&ChildOf, With<PlayerLine>>();
    let parent = lines.single(app.world()).unwrap().0;
    let mut clock = app
        .world_mut()
        .query_filtered::<&ChildOf, With<ClockText>>();
    assert_eq!(clock.single(app.world()).unwrap().0, parent);
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    let id = sim.player().unwrap();
    assert!(sim.despawn_agent(id));
    frames(&mut app, 2);
    assert_eq!(text::<PlayerLine>(&mut app), "");
    assert_eq!(text::<NoteText>(&mut app), act_text::EVICTED);
}

/// Ohne Spieler bleibt es beim Namen, und in Aufnahmen entsteht nicht einmal das
/// Fadenkreuz. Eine Aufnahme mit Spieler hat alle Knoten.
#[test]
fn ohne_spieler_nur_der_name() {
    let mut app = drawn_app();
    // Schon die Ressource änderte in Aufnahmen einzelne Pixel.
    assert!(!app.world().contains_resource::<AimedObject>());
    tap(&mut app, KeyCode::Tab);
    look(&mut app, "a_flat_2_stove");
    assert_eq!(*app.world().resource::<Aim>(), Aim::Object("stove".into()));
    assert_eq!(text::<AimHint>(&mut app), "Herd");
    let mut spans = app.world_mut().query::<&OfferLine>();
    assert_eq!(spans.iter(app.world()).count(), 0);

    let dots = |app: &mut App| {
        let mut dots = app.world_mut().query::<&Crosshair>();
        dots.iter(app.world()).count()
    };
    assert_eq!(dots(&mut app), 1);
    app.world_mut().resource_mut::<Clockwork>().held = true;
    app.world_mut().run_system_once(aim::spawn).unwrap();
    assert_eq!(dots(&mut app), 1, "Aufnahme ohne Spieler");

    let mut held = player_app_with(|app| {
        app.world_mut().resource_mut::<Clockwork>().held = true;
        app.add_plugins((ActPlugin, ActHudPlugin))
            .add_systems(Startup, spawn.after(aim::spawn));
    });
    assert_eq!(dots(&mut held), 1, "Aufnahme mit Spieler");
    let mut boxes = held.world_mut().query::<&ProgressBox>();
    assert_eq!(boxes.iter(held.world()).count(), 1);
}
