//! Ein Abend in der Kneipe mit den Tasten des Spiels, ab der Vorlage `start/kneipe`.

use super::*;
use crate::act::tests::{begin, doing, finish, look, note, offered, place, playing, sim, stand_at};
use crate::args;
use crate::intent_log::OutgoingPose;
use crate::locks::tests::{foot, now, put};
use crate::player::EYE_HEIGHT;
use crate::player::tests::{frames, tap};
use city_core::SimTime;

const SIT: &str = "pub.sit";

fn chair(app: &App, key: &str) -> (Vec3, Vec3) {
    let furn = &app.world().resource::<Furniture>().0;
    let p = furn.placements.iter().find(|p| p.object == key).unwrap();
    (origin(p), turn(p.pose.rot, Vec3::Z))
}

/// Stellt ihn hinter einen freien Stuhl und lässt ihn den ansehen.
fn behind_a_chair(app: &mut App) -> String {
    let all = (1..=10).map(|i| format!("pub_chair_{i}"));
    let free = |key: &String| {
        let options = sim(app).player_options(object_id("mini", key));
        let busy = |e: &city_sim::InteractionError| {
            use city_sim::InteractionError::{SlotOccupied, SlotReserved};
            matches!(e, SlotOccupied { .. } | SlotReserved { .. })
        };
        !options[0].blocked.as_ref().is_some_and(busy)
    };
    let key = all.into_iter().find(free).expect("ein freier Stuhl");
    let (at, ahead) = chair(app, &key);
    put(app, at - ahead * 0.8, at);
    frames(app, 3);
    look(app, &key);
    key
}

fn eye(app: &mut App) -> Vec3 {
    let world = app.world_mut();
    let mut cam = world.query_filtered::<&Transform, With<FlyCam>>();
    cam.single(world).unwrap().translation
}

/// Bestellt und zahlt.
fn order(app: &mut App, interaction: &str) {
    stand_at(app, "pub_tap_1");
    begin(app, interaction);
    finish(app, KeyCode::Digit1);
    stand_at(app, "pub_counter_1");
    tap(app, KeyCode::KeyE);
    frames(app, 3);
    for _ in 0..60 * 600 {
        if !doing(app).busy() {
            break;
        }
        // Umsehen hält ihn in der Schlange.
        app.world_mut().resource_mut::<Player>().yaw += 0.01;
        app.update();
    }
    assert!(!sim(app).player_carried()[0].unpaid, "{}", note(app));
}

#[test]
fn ein_abend_mit_den_tasten() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scenarios/start/kneipe.ron"
    );
    let args = args::parse(["--scenario", path].map(String::from).into_iter()).unwrap();
    let mut scenario = crate::read_scenario(&args).unwrap();
    let args = crate::entry::start_of(&args, &mut scenario).unwrap();
    let mut app = playing(&args, 60.0, SimTime::at(6, 20, 50), None);
    assert_eq!(place(&app), "sidewalk_b");
    // Einen Meter vor der Tür der Kneipe, nicht vor der des Treppenhauses.
    assert!((foot(&app) - Vec3::new(36.0, 0.0, 1.0)).length() < 0.1);

    stand_at(&mut app, "pub_tap_1");
    let names: Vec<_> = offered(&app).rows.iter().map(|r| &*r.name).collect();
    assert_eq!(names.len(), 5, "{names:?}");
    assert!(names.iter().all(|n| !n.contains("zu viel")), "{names:?}");
    begin(&mut app, "goods.take_pub_gedeck");
    finish(&mut app, KeyCode::Digit1);
    behind_a_chair(&mut app);
    let why = |app: &App| offered(app).rows[0].blocked.clone();
    assert_eq!(why(&app).as_deref(), Some("erst bezahlen"));
    // Ohne zu zahlen gibt er es zurück, und dann fehlt es.
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 3);
    assert_eq!(why(&app).as_deref(), Some("erst etwas bestellen"));

    order(&mut app, "goods.take_pub_gedeck");
    let key = behind_a_chair(&mut app);
    let (at, ahead) = chair(&app, &key);
    let stood = foot(&app);
    begin(&mut app, SIT);
    frames(&mut app, 60);
    let seat = at + ahead * AHEAD + Vec3::Y * SEATED_EYE;
    assert!(eye(&mut app).distance(seat) < 1e-3);
    // Er sieht über den Tisch. Für die Simulation steht er, wo er war.
    let yaw = app.world().resource::<Player>().yaw.to_radians();
    assert!(Vec3::new(-yaw.sin(), 0.0, -yaw.cos()).dot(ahead) > 0.999);
    assert_eq!(foot(&app), stood);
    let pose = app.world().resource::<OutgoingPose>().0.unwrap();
    assert!((pose.eye - stood - Vec3::Y * EYE_HEIGHT).length() < 1e-3);
    // Umsehen geht.
    app.world_mut().resource_mut::<Player>().yaw += 40.0;
    let turned = app.world().resource::<Player>().yaw;
    frames(&mut app, 5);
    assert_eq!(app.world().resource::<Player>().yaw, turned);

    // Früher auf: Er steht wieder da und hat sein Glas noch.
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 60);
    assert!(eye(&mut app).distance(stood + Vec3::Y * EYE_HEIGHT) < 1e-3);
    assert_eq!(sim(&app).player_carried().len(), 1);
    look(&mut app, &key);
    begin(&mut app, SIT);
    finish(&mut app, KeyCode::Digit3);
    assert_eq!(sim(&app).player_carried().len(), 0);
    assert_eq!(note(&app), "Fertig: In der Kneipe sitzen");

    // Erst aufstehen: So lange gleitet die Kamera zurück.
    frames(&mut app, 60);
    // Die Karte fragt nach, und das nächste Glas ist zu viel.
    stand_at(&mut app, "pub_tap_1");
    let rows = &offered(&app).rows;
    let asks = |id: &str| {
        let row = rows.iter().find(|r| r.id == id).unwrap();
        row.name.ends_with(crate::act_text::TOO_MUCH)
    };
    assert!(asks("goods.take_pub_beer") && !asks("goods.take_pub_coffee"));
    order(&mut app, "goods.take_pub_beer");
    behind_a_chair(&mut app);
    begin(&mut app, SIT);
    finish(&mut app, KeyCode::Digit3);
    assert_eq!(note(&app), "Das war eins zu viel\nDas gibt einen Kater");
    frames(&mut app, 60);

    // Bezahlt und hinausgegangen: Es bleibt stehen.
    order(&mut app, "goods.take_pub_coffee");
    put(
        &mut app,
        Vec3::new(36.0, 0.0, 1.2),
        Vec3::new(36.0, 0.0, 9.0),
    );
    frames(&mut app, 5);
    assert_eq!(note(&app), "Stehen gelassen: 1 × Tasse Kaffee");
    assert!(now(&app) < SimTime::at(6, 23, 0));
}
