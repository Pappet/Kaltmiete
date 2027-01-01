//! Die Knoten der Vermietung, ohne zu zeichnen.

use super::*;
use crate::act_hud::{self, ActHudPlugin};
use crate::aim;
use crate::compass;
use crate::doors::tests::player_app_with;
use crate::hud::CHAR_WIDTH;
use crate::player::tests::tap;
use crate::post_hud::{self, PostBox, PostHudPlugin};
use crate::post_text::POST_CHARS;
use crate::{act, lapse, letting, post, till};

fn living() -> App {
    let mut app = player_app_with(|app| {
        app.add_plugins((act::ActPlugin, ActHudPlugin, post::PostPlugin))
            .add_plugins((PostHudPlugin, lapse::LapsePlugin, till::TillPlugin))
            .add_plugins((letting::LettingPlugin, LettingHudPlugin))
            .add_systems(
                Startup,
                (compass::spawn, act_hud::spawn, post_hud::spawn, spawn)
                    .chain()
                    .after(aim::spawn),
            );
    });
    tap(&mut app, KeyCode::Tab);
    app
}

/// Er liegt genau am Platz des Postfachs und ist so breit: Dafür ist schon gerechnet, was neben
/// ihm frei bleibt. In der Höhe passt der vollste Kasten (`LETTING_HEIGHT`).
#[test]
fn kasten_am_platz_des_postfachs() {
    let mut app = living();
    let world = app.world_mut();
    let place = |node: &Node| (node.right, node.left, node.top, node.bottom, node.width);
    let mut post = world.query_filtered::<&Node, With<PostBox>>();
    let post = place(post.single(world).unwrap());
    let mut ours = world.query_filtered::<(&Node, &Visibility), With<LettingBox>>();
    let (node, shown) = ours.single(world).unwrap();
    assert_eq!(place(node), post);
    assert_eq!(*shown, Visibility::Hidden);
    let widest = POST_CHARS as f32 * CHAR_WIDTH * LABEL_SIZE;
    assert!(widest <= POST_WIDTH - 2.0 * PADDING.x);
}

/// Offen zeigt er Zeilen und Tasten, im Beobachter und geschlossen nichts.
#[test]
fn kasten_zeigt_die_seite() {
    let mut app = living();
    // Ohne Haus schlösse ihn `letting::settle`; in Aufnahmen und hier zählt nur die Anzeige.
    let open = |app: &mut App| {
        let mut found = app
            .world_mut()
            .query_filtered::<&Visibility, With<LettingBox>>();
        *found.single(app.world()).unwrap() != Visibility::Hidden
    };
    for (on, mode, expected) in [
        (true, ViewMode::FirstPerson, true),
        (true, ViewMode::Observer, false),
        (false, ViewMode::FirstPerson, false),
    ] {
        app.insert_resource(mode);
        app.world_mut().resource_mut::<Lettings>().open = on;
        app.world_mut().run_system_cached(show).unwrap();
        assert_eq!(open(&mut app), expected, "{on} {mode:?}");
        if !expected {
            continue;
        }
        let world = app.world_mut();
        let mut lines = world.query::<(&LettingLine, &Text, &Node)>();
        let lines = lines.iter(world);
        let lines = lines.filter(|(.., node)| node.display != Display::None);
        let mut lines: Vec<_> = lines.map(|(at, text, _)| (at.1, text.0.clone())).collect();
        lines.sort();
        assert_eq!(
            lines,
            [
                (0, "Keine Wohnung ist frei.".to_owned()),
                (0, "Wohnungen · 0 von 0 vermietet".to_owned()),
            ]
        );
        let mut keys = world.query_filtered::<&Text, With<KeysText>>();
        assert_eq!(keys.single(world).unwrap().0, "M schließt");
    }
}
