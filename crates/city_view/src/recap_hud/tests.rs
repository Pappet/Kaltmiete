//! Die Knoten der Seite im laufenden Spiel, ohne zu zeichnen.

use super::*;
use crate::act::ActPlugin;
use crate::act_hud::{self, ActHudPlugin};
use crate::doors::tests::player_app_with;
use crate::player::tests::{frames, tap};
use crate::post::PostPlugin;
use crate::post_hud::{self, PostHudPlugin};
use crate::recap::RecapPlugin;
use crate::{aim, compass, hud};
use city_core::Intent;
use city_sim::object_id;

/// Zu sehen nur, solange sie offen ist und zu Fuß; die Fußzeile erst nach der Sperre. Im
/// Postfach stehen die Tasten dazu, sobald es einen Rückblick gibt.
#[test]
fn seite_zeigt_den_rueckblick() {
    let mut app = player_app_with(|app| {
        app.add_plugins((ActPlugin, ActHudPlugin, PostPlugin, PostHudPlugin))
            .add_plugins((RecapPlugin { auto: true }, RecapHudPlugin))
            .add_systems(
                Startup,
                (compass::spawn, act_hud::spawn, post_hud::spawn)
                    .chain()
                    .after(aim::spawn),
            )
            .add_systems(Startup, spawn.after(hud::spawn));
    });
    let visible = |app: &mut App| {
        let mut found = app
            .world_mut()
            .query_filtered::<&Visibility, With<RecapPage>>();
        *found.single(app.world()).unwrap() != Visibility::Hidden
    };
    let single = |app: &mut App, of: Single| {
        let mut found = app.world_mut().query::<(&Single, &Text)>();
        let mut all = found.iter(app.world());
        all.find(|(s, _)| **s == of).unwrap().1.0.clone()
    };
    let hint = |app: &mut App| {
        let mut found = app.world_mut().query_filtered::<&Text, With<RecapKeys>>();
        found.single(app.world()).unwrap().0.clone()
    };
    app.update();
    assert!(!visible(&mut app) && hint(&mut app).is_empty());

    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    let choose = Intent::ChooseInteraction {
        object: object_id("mini", "a_flat_2_bed"),
        interaction: "bed.sleep".into(),
    };
    sim.push_intent(sim.now(), choose).unwrap();
    sim.step();
    assert!(
        sim.player_task().is_some(),
        "{} {:?}",
        sim.now(),
        sim.drain_task_events()
    );
    sim.run_until(sim.now() + 5 * city_core::SimTime::TICKS_PER_HOUR, true);
    sim.push_intent(sim.now(), Intent::AbortInteraction)
        .unwrap();
    sim.step();
    assert!(sim.player_recap().unwrap().last.is_some());
    // Zu Fuß meldete die Ansicht einen anderen Raum; geschlafen hat er deshalb schon.
    tap(&mut app, KeyCode::Tab);
    assert_eq!(hint(&mut app), "B Rückblick · U von selbst: an");
    assert!(app.world().resource::<Review>().open);
    assert!(visible(&mut app));
    assert_eq!(
        single(&mut app, Single::Balance),
        "Kontostand um 05:00: 250,00 €"
    );
    assert_eq!(single(&mut app, Single::Close), "");
    let mut found = app.world_mut().query::<(&RecapLine, &Text, &Node)>();
    let shown = found.iter(app.world());
    let shown = shown.filter(|(_, _, node)| node.display != Display::None);
    let mut shown: Vec<_> = shown.map(|(at, text, _)| (at.1, text.0.clone())).collect();
    shown.sort();
    assert_eq!(shown.len(), 3, "je Abschnitt eine Zeile: {shown:?}");
    frames(&mut app, 120);
    assert_eq!(single(&mut app, Single::Close), recap_text::CLOSE);

    // Ein Bild des Beobachters zeigt sie nicht.
    app.insert_resource(ViewMode::Observer);
    app.update();
    assert!(!visible(&mut app));
    app.insert_resource(ViewMode::FirstPerson);
    app.update();
    assert!(visible(&mut app));
    tap(&mut app, KeyCode::Space);
    assert!(!visible(&mut app));
    tap(&mut app, KeyCode::KeyP);
    tap(&mut app, KeyCode::KeyU);
    assert_eq!(hint(&mut app), "B Rückblick · U von selbst: aus");
    app.world_mut().resource_mut::<Clockwork>().held = true;
    app.update();
    assert!(hint(&mut app).is_empty(), "Aufnahme");
}
