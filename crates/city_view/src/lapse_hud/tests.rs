//! Der Kasten im laufenden Spiel, ohne zu zeichnen.

use super::*;
use crate::act::ActPlugin;
use crate::act_hud::{self, ActHudPlugin};
use crate::act_text::OFFER_CHARS;
use crate::aim;
use crate::compass;
use crate::doors::tests::player_app_with;
use crate::hud::{CHAR_WIDTH, HudBoxes, TOP_COLUMN_WIDTH};
use crate::lapse::{LapsePlugin, Panel, What};
use crate::player::tests::{frames, tap};
use crate::post::PostPlugin;
use crate::post_hud::{self, PostBox, PostHudPlugin};
use city_core::{ObjectId, SimTime};

fn living() -> App {
    let mut app = player_app_with(|app| {
        app.add_plugins((ActPlugin, ActHudPlugin, PostPlugin, PostHudPlugin))
            .add_plugins((LapsePlugin, LapseHudPlugin))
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

fn open<T: Component>(app: &mut App) -> bool {
    let mut found = app.world_mut().query_filtered::<&Visibility, With<T>>();
    *found.single(app.world()).unwrap() != Visibility::Hidden
}

fn lines(app: &mut App) -> [String; 3] {
    let mut found = app.world_mut().query::<(&LapseLine, &Text)>();
    let of = |line| {
        let mut all = found.iter(app.world());
        all.find(|(l, _)| **l == line).unwrap().1.0.clone()
    };
    [LapseLine::Title, LapseLine::Goal, LapseLine::Keys].map(of)
}

/// Der Kasten folgt `R`, zeigt die eingestellte Zeit und steht nie neben dem Postfach.
#[test]
fn kasten_zeigt_die_zeit() {
    let mut app = living();
    assert!(!open::<LapseBox>(&mut app));
    tap(&mut app, KeyCode::KeyR);
    assert!(open::<LapseBox>(&mut app));
    let [title, goal, keys] = lines(&mut app);
    assert_eq!(title, "Warten");
    assert!(goal.starts_with("Bis ") && goal.contains(" · "), "{goal}");
    assert_eq!(keys, "↑↓ Zeit · Eingabe wartet · R schließt");
    tap(&mut app, KeyCode::ArrowDown);
    assert_eq!(lines(&mut app)[1], "Bis etwas geschieht");
    tap(&mut app, KeyCode::KeyP);
    assert_eq!(
        (open::<LapseBox>(&mut app), open::<PostBox>(&mut app)),
        (false, true)
    );
    tap(&mut app, KeyCode::KeyR);
    assert_eq!(
        (open::<LapseBox>(&mut app), open::<PostBox>(&mut app)),
        (true, false)
    );
    tap(&mut app, KeyCode::Tab);
    assert!(!open::<LapseBox>(&mut app));
    tap(&mut app, KeyCode::Tab);
    frames(&mut app, 3);
    assert!(!open::<LapseBox>(&mut app), "geschlossen");
}

/// Er steht am Platz des Postfachs, ist nie breiter und lässt so dieselben Stellen frei.
/// Schilder weichen ihm.
#[test]
fn kasten_an_seinem_platz() {
    let mut app = living();
    let mut frame = app
        .world_mut()
        .query_filtered::<(Entity, &Node), With<LapseBox>>();
    let (entity, node) = frame.single(app.world()).unwrap();
    assert_eq!(node.position_type, PositionType::Absolute);
    assert_eq!((node.right, node.left), (px(MARGIN), auto()));
    assert_eq!((node.top, node.bottom), (px(TOP_COLUMN), auto()));
    let world = app.world_mut();
    let mut boxed = world.entity_mut(entity);
    boxed.insert(InheritedVisibility::VISIBLE);
    boxed.get_mut::<ComputedNode>().unwrap().size = Vec2::splat(123.0);
    world.run_system_cached(act_hud::collect_boxes).unwrap();
    let boxes = &world.resource::<HudBoxes>().0;
    assert!(boxes.iter().any(|b| b.width() == 123.0), "{boxes:?}");

    let sim = &app.world().resource::<Sim>().0;
    let interaction = "bed.sleep".to_owned();
    let what = [
        What::Wait,
        What::Sleep {
            object: ObjectId(1),
            interaction: interaction.clone(),
        },
        What::SleepOn { interaction },
    ];
    let width = |text: &str, size: f32| text.chars().count() as f32 * CHAR_WIDTH * size + 16.0;
    let ends = (1..=16).map(|half| sim.now() + half * 30 * SimTime::TICKS_PER_MINUTE);
    let mut widest = 0.0_f32;
    for what in what {
        for until in ends.clone().map(Some).chain([None]) {
            let what = what.clone();
            let page = lapse_text::page(
                &Panel {
                    what,
                    until,
                    set: None,
                },
                sim,
            );
            for (text, size) in [
                (page.title, TEXT_SIZE),
                (&page.goal, TEXT_SIZE),
                (page.keys, LABEL_SIZE),
            ] {
                widest = widest.max(width(text, size));
            }
        }
    }
    assert!(widest <= post_hud::POST_WIDTH, "{widest} px");
    // Ab 1008 Pixeln Fensterbreite bleibt so auch der Platz unter dem Kompass frei.
    assert!((1008.0 + TOP_COLUMN_WIDTH) / 2.0 <= 1008.0 - MARGIN - widest);
    // Unter 800 Pixeln Breite läge er im Fadenkreuz, das breiteste Angebot passt ab 1440.
    let left = |window: f32| window - MARGIN - widest;
    assert!(400.0 + 4.0 < left(800.0));
    let offer = OFFER_CHARS[1] as f32 * CHAR_WIDTH * LABEL_SIZE + 16.0;
    assert!(720.0 + offer / 2.0 <= left(1440.0));
}
