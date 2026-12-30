use super::*;
use crate::aim::AimHint;
use crate::daylight::DaylightPlugin;
use crate::doors::tests::player_app_with;
use crate::locks::tests::{beside, foot, put};
use crate::player::EYE_HEIGHT;
use crate::player::tests::{frames, tap};
use bevy::prelude::Visibility;
use city_core::{PlaceId, SimTime};
use city_graybox::LightSwitch;

/// Das Viertel mit Spieler, Bild und Licht, nachts um halb vier.
fn night() -> App {
    let mut app = player_app_with(|app| {
        app.add_plugins((HandsPlugin, DaylightPlugin));
    });
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    sim.run_until(SimTime::at(1, 3, 30), true);
    tap(&mut app, KeyCode::Tab);
    app
}

fn switch(app: &App, key: &str) -> LightSwitch {
    let all = &app.world().resource::<Switches>().0;
    all.iter().find(|s| s.key == key).unwrap().clone()
}

/// Stellt den Spieler `away` Meter vor den Schalter, mit Blick auf ihn.
fn face(app: &mut App, s: &LightSwitch, away: f32) {
    let middle = [0, 1, 2].map(|i| (s.min_mm[i] + s.max_mm[i]) as f32 / 2_000.0);
    let normal = Vec3::from(s.facing.normal().map(|n| n as f32));
    let middle = Vec3::from(middle);
    let floor = 3.0 * f32::from(s.floor);
    look(app, s, (middle + normal * away).with_y(floor));
}

/// Stellt ihn nach `at` mit Blick auf den Schalter.
fn look(app: &mut App, s: &LightSwitch, at: Vec3) {
    let middle = [0, 1, 2].map(|i| (s.min_mm[i] + s.max_mm[i]) as f32 / 2_000.0);
    let middle = Vec3::from(middle);
    put(app, at, middle);
    let down = at.y + EYE_HEIGHT - middle.y;
    let away = (middle - at).with_y(0.0).length();
    app.world_mut().resource_mut::<Player>().pitch = -down.atan2(away).to_degrees();
    // Bis kein Blatt mehr schwingt.
    frames(app, 25);
}

fn aim(app: &App) -> &Aim {
    app.world().resource()
}

fn lit(app: &App, place: PlaceId) -> bool {
    app.world().resource::<Lit>().0.contains(&place)
}

fn hint(app: &mut App) -> Option<String> {
    let mut hints = (app.world_mut()).query_filtered::<(&Text, &Visibility), With<AimHint>>();
    let (text, vis) = hints.single(app.world()).unwrap();
    (*vis != Visibility::Hidden).then(|| text.0.clone())
}

/// Stellt den Spieler in die Tür des Schalters, `depth` hinter der Wandlinie im Raum: Dort
/// steht nie ein Möbel.
fn at_door(app: &mut App, s: &LightSwitch, depth: f32) {
    let doors = &app.world().resource::<crate::doors::Doors>().all;
    let door = doors.iter().find(|d| d.opening.portal == s.portal).unwrap();
    let foot = beside(&door.opening, s.place, depth, 0.0);
    look(app, s, foot);
}

/// Jeder Schalter ist von der Tür aus zu treffen, aus 2,3 m keiner mehr.
#[test]
fn jeder_schalter_liegt_im_fadenkreuz() {
    let mut app = night();
    let all = app.world().resource::<Switches>().0.clone();
    assert_eq!(all.len(), 50);
    for s in &all {
        for depth in [0.4, 0.8] {
            at_door(&mut app, s, depth);
            assert_eq!(*aim(&app), Aim::Switch(s.place), "{} aus {depth} m", s.key);
        }
    }
    let s = switch(&app, "a_flat_2_room");
    face(&mut app, &s, 2.3);
    assert_ne!(*aim(&app), Aim::Switch(s.place));
}

/// `E` schaltet, hin und her, und das Licht bleibt danach, wie es ist: Stehen, Gehen und
/// Wiederkommen ändern nichts. In der Pause tut die Taste nichts.
#[test]
fn e_schaltet_das_licht() {
    let mut app = night();
    let s = switch(&app, "a_flat_2_room");
    face(&mut app, &s, 0.7);
    assert!(lit(&app, s.place), "beim Einzug brennt Licht");
    assert_eq!(hint(&mut app).unwrap(), "Lichtschalter\nE ausschalten");
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 5);
    assert!(!lit(&app, s.place));
    let by_hand = |app: &App| app.world().resource::<Sim>().0.lamp_by_hand(s.place);
    assert_eq!(by_hand(&app), Some(false));
    assert_eq!(hint(&mut app).unwrap(), "Lichtschalter\nE einschalten");

    let bath = switch(&app, "a_flat_2_bath");
    face(&mut app, &bath, 0.7);
    assert!(!lit(&app, bath.place), "Hineingehen macht kein Licht");
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 5);
    assert!(lit(&app, bath.place));
    face(&mut app, &s, 0.7);
    assert!(lit(&app, bath.place) && !lit(&app, s.place));

    app.world_mut().resource_mut::<Clockwork>().paused = true;
    tap(&mut app, KeyCode::KeyE);
    app.world_mut().resource_mut::<Clockwork>().paused = false;
    frames(&mut app, 5);
    assert!(!lit(&app, s.place));
}

/// Auch im Arbeitslicht zeigt der Schalter, was an ist, und schaltet richtig herum.
#[test]
fn im_arbeitslicht_schaltet_er_auch() {
    let mut app = night();
    app.insert_resource(crate::daylight::LightMode::Fixed);
    let s = switch(&app, "a_flat_2_room");
    face(&mut app, &s, 0.7);
    for want in [false, true, false] {
        tap(&mut app, KeyCode::KeyE);
        frames(&mut app, 5);
        assert_eq!(lit(&app, s.place), want);
    }
    app.insert_resource(crate::daylight::LightMode::Day);
    frames(&mut app, 2);
    assert!(!lit(&app, s.place));
}

/// Im Treppenhaus brennt das Zeitlicht, solange er da ist. Schalter gibt es dort nicht.
#[test]
fn treppenhaus_bleibt_automatisch() {
    let mut app = night();
    frames(&mut app, 5);
    let plan = |app: &App, key: &str| {
        let (_, plan) = app.world().resource::<Content>().plan().unwrap();
        plan.place_id(key).unwrap()
    };
    let stairs = plan(&app, "a_stairs_0");
    let at = foot(&app).to_array().map(|m| meters_to_mm(f64::from(m)));
    let here = app.world().resource::<Content>().layout.place_at_mm(at);
    assert_eq!(here, Some(stairs), "er beginnt im Treppenhaus");
    assert!(lit(&app, stairs));
    let home = switch(&app, "a_flat_2_room");
    face(&mut app, &home, 0.7);
    assert!(!lit(&app, stairs));
}
