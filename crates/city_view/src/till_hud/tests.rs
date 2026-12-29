//! Der Kasten der Kasse, ohne zu zeichnen.

use super::*;
use crate::act::ActPlugin;
use crate::act_hud::{self, ActHudPlugin};
use crate::doors::tests::player_app_with;
use crate::lapse::LapsePlugin;
use crate::player::tests::{frames, tap};
use crate::post::PostPlugin;
use crate::till_flow::{Line, Press, Sale};
use crate::{aim, compass, post_hud};
use bevy::ecs::system::RunSystemOnce;
use city_core::Money;

fn living() -> App {
    let mut app = player_app_with(|app| {
        app.init_resource::<Desk>()
            .add_plugins((ActPlugin, ActHudPlugin, PostPlugin, LapsePlugin))
            .add_systems(
                Startup,
                (compass::spawn, act_hud::spawn, post_hud::spawn, spawn)
                    .chain()
                    .after(aim::spawn),
            );
    });
    tap(&mut app, KeyCode::Tab);
    frames(&mut app, 2);
    app
}

fn set(app: &mut App, desk: Desk) {
    app.insert_resource(desk);
    app.world_mut().run_system_once(show).unwrap();
}

/// Sichtbare Zeilen von oben.
fn lines(app: &mut App) -> Vec<String> {
    let mut frame = app
        .world_mut()
        .query_filtered::<&Visibility, With<TillBox>>();
    if *frame.single(app.world()).unwrap() == Visibility::Hidden {
        return Vec::new();
    }
    let mut found = app.world_mut().query::<(&TillLine, &Text, &Node)>();
    let on = found.iter(app.world());
    on.filter(|(.., node)| node.display != Display::None)
        .map(|(_, text, _)| text.0.clone())
        .collect()
}

/// Der Kasten steht nur im Dienst und nur aus den eigenen Augen, und je Schritt nur mit
/// dem, was dazugehört.
#[test]
fn kasten_je_schritt() {
    let mut app = living();
    set(&mut app, Desk::default());
    assert_eq!(lines(&mut app), Vec::<String>::new());
    let line = Line {
        name: "Imbiss".into(),
        price: Money(300),
    };
    let mut desk = Desk::serving_for_test(Sale::new(vec![line], 7));
    set(&mut app, desk.clone());
    let keys = "Eingabe scannt\nK automatisch · F abbrechen";
    assert_eq!(lines(&mut app), ["Imbiss · 3,00 €", keys]);
    for _ in 0..2 {
        desk.serving.as_mut().unwrap().sale.press(Press::Next);
    }
    set(&mut app, desk);
    let shown = lines(&mut app);
    assert_eq!(shown.len(), 3, "{shown:?}");
    assert!(shown[0].starts_with("Summe 3,00 €\nBekommen "));
    assert!(shown[1].contains("[1 €]"));
    app.insert_resource(ViewMode::Observer);
    app.world_mut().run_system_once(show).unwrap();
    assert_eq!(lines(&mut app), Vec::<String>::new());
}

/// Der Balken füllt sich bis zur Grenze und wird nach der Höchstdauer gelb.
#[test]
fn balken_zeigt_die_zeit() {
    let desk = Desk::serving_for_test(Sale::new(Vec::new(), 7));
    let time = |ticks| desk.open().unwrap().time(city_core::SimTime(ticks), 0.0);
    assert_eq!(time(0), (0.0, false));
    assert_eq!(time(135), (0.5, false));
    assert!(!time(180).1 && time(181).1);
    assert_eq!(time(400), (1.0, true));
}
