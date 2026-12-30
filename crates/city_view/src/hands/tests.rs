use super::*;
use crate::aim::AimHint;
use crate::daylight::DaylightPlugin;
use crate::doors::tests::player_app_with;
use crate::graybox::Occluders;
use crate::locks::distance;
use crate::locks::tests::{beside, door, foot, handle, put, walk};
use crate::player::EYE_HEIGHT;
use crate::player::tests::{frames, key, tap};
use bevy::prelude::Visibility;
use city_core::{PlaceId, SimTime};
use city_graybox::{LightSwitch, Opening};

/// Das Viertel mit Spieler, Bild und Licht, nachts um halb vier.
fn night() -> App {
    from(SimTime::at(1, 3, 30))
}

fn from(at: SimTime) -> App {
    let mut app = player_app_with(|app| {
        app.add_plugins((HandsPlugin, DaylightPlugin));
    });
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    sim.run_until(at, true);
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

fn state(app: &App, o: &Opening) -> (f32, bool) {
    let mut doors = app.world().resource::<Doors>().all.iter();
    let door = doors.find(|d| d.opening == *o).unwrap();
    (door.state.open(), door.held_from.is_some())
}

/// Sieht auf die Mitte der Tür in Brusthöhe.
fn face_door(app: &mut App, o: &Opening, at: Vec3) {
    let c = o.center();
    let goal = Vec3::new(c.x, c.y + 1.2, c.z);
    put(app, at, goal);
    let away = (goal - at).with_y(0.0).length();
    let down = EYE_HEIGHT - 1.2;
    app.world_mut().resource_mut::<Player>().pitch = -down.atan2(away).to_degrees();
    frames(app, 3);
}

/// Eine geschlossene Tür hält ihn auf. `E` öffnet sie, sie bleibt offen, auch wenn er weit
/// weg ist, und `E` schließt sie wieder.
#[test]
fn e_oeffnet_und_schliesst_die_tuer() {
    let mut app = night();
    let o = door(&app, "a_flat_2_room", "a_stairs_0");
    let (home, stairs) = (o.a, o.b);
    let closed = Aim::Door {
        portal: o.portal,
        open: false,
    };
    face_door(&mut app, &o, beside(&o, home, 1.0, 0.0));
    assert_eq!(*aim(&app), closed);
    assert_eq!(hint(&mut app).unwrap(), "Tür\nE öffnen");
    walk(&mut app, 60);
    let gap = distance(&o, foot(&app));
    assert!((0.29..0.31).contains(&gap), "{gap}");
    assert_eq!(state(&app, &o), (0.0, false));

    face_door(&mut app, &o, beside(&o, home, 1.0, 0.0));
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 20);
    assert_eq!(state(&app, &o), (1.0, true));
    assert_eq!(hint(&mut app).unwrap(), "Tür\nE schließen");
    walk(&mut app, 70);
    let layout = &app.world().resource::<Content>().layout;
    let at = foot(&app).to_array().map(|m| meters_to_mm(f64::from(m)));
    assert_eq!(layout.place_at_mm(at), Some(stairs), "{}", foot(&app));
    frames(&mut app, 300);
    assert_eq!(state(&app, &o), (1.0, true), "bleibt offen");

    face_door(&mut app, &o, beside(&o, stairs, 1.3, 0.0));
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 20);
    assert_eq!(
        state(&app, &o),
        (0.0, false),
        "sofort, nicht nach zwei Sekunden"
    );
    walk(&mut app, 60);
    assert!(distance(&o, foot(&app)) > 0.29, "wieder zu");
}

/// Jede Tür, durch die er darf, geht von beiden Seiten auf und wieder zu, auch von der
/// Seite, auf der ihr Blatt steht. Ladentüren haben kein `E`.
#[test]
fn jede_tuer_laesst_sich_bedienen() {
    // Bis der erste Bewohner aufsteht, ist es fertig.
    let mut app = from(SimTime::at(1, 1, 30));
    let all = app.world().resource::<Doors>().all.clone();
    let mut used = 0;
    for d in &all {
        let o = &d.opening;
        for (here, there) in [(o.a, o.b), (o.b, o.a)] {
            face_door(&mut app, o, beside(o, here, 1.0, 0.0));
            if *aim(&app) == Aim::Locked(o.portal) {
                continue;
            }
            let name = format!("{} | {} aus {here:?}", o.a_key, o.b_key);
            if !d.by_handle() {
                assert_eq!(*aim(&app), Aim::Nothing, "{name}");
                continue;
            }
            for close_from in [here, there] {
                face_door(&mut app, o, beside(o, here, 1.0, 0.0));
                tap(&mut app, KeyCode::KeyE);
                frames(&mut app, 20);
                assert_eq!(state(&app, o), (1.0, true), "{name}");
                face_door(&mut app, o, beside(o, close_from, 1.3, 0.0));
                if !state(&app, o).1 {
                    // Er dürfte nicht zurück: Sie fällt von selbst zu.
                    frames(&mut app, 20);
                    assert_eq!(state(&app, o).0, 0.0, "{name}");
                    continue;
                }
                let open = Aim::Door {
                    portal: o.portal,
                    open: true,
                };
                assert_eq!(*aim(&app), open, "{name}, zu aus {close_from:?}");
                tap(&mut app, KeyCode::KeyE);
                frames(&mut app, 20);
                assert_eq!(state(&app, o), (0.0, false), "{name}");
            }
            used += 1;
        }
    }
    assert!(used > 80, "{used}");
}

/// Schließt er, während er in der Tür oder vor ihrem Blatt steht, wartet das Blatt: Es
/// kommt seinem Auge nie nahe, und niemand rückt ihn. Er kommt in beide Richtungen weg, und
/// danach geht die Tür zu.
#[test]
fn schliessen_klemmt_niemanden_ein() {
    let mut app = night();
    let o = door(&app, "a_flat_2_room", "a_stairs_0");
    for opened_from in [o.a, o.b] {
        for (side, depth) in [(o.a, 0.7), (o.a, 0.3), (o.a, 0.05), (o.b, 0.3), (o.b, 0.7)] {
            for goal in [o.a, o.b] {
                let name = format!("auf aus {opened_from:?}, {depth} m in {side:?}, nach {goal:?}");
                put(&mut app, beside(&o, opened_from, 1.0, 0.0), Vec3::ZERO);
                frames(&mut app, 3);
                handle(&mut app, &o, opened_from, true);
                frames(&mut app, 20);
                assert_eq!(state(&app, &o), (1.0, true), "{name}");
                let start = beside(&o, side, depth, 0.0);
                put(&mut app, start, beside(&o, goal, 3.0, 0.0));
                frames(&mut app, 3);
                handle(&mut app, &o, side, false);
                let near = |app: &App| {
                    let eye = foot(app) + Vec3::Y * EYE_HEIGHT;
                    let occluders = app.world().resource::<Occluders>();
                    let mut ways = [Vec3::X, Vec3::Z].into_iter().map(|d| d * 0.05);
                    ways.any(|d| occluders.door_between(eye - d, eye + d, None))
                };
                for _ in 0..40 {
                    app.update();
                    assert!(!near(&app), "{name}");
                }
                assert!(foot(&app).distance(start) < 0.001, "{name}: gerückt");
                assert!(!state(&app, &o).1, "{name}");
                key(&mut app, KeyCode::KeyW, true);
                for _ in 0..80 {
                    app.update();
                    assert!(!near(&app), "{name}, beim Gehen");
                }
                key(&mut app, KeyCode::KeyW, false);
                frames(&mut app, 30);
                // War das Blatt schon zu, hält es ihn auf; sonst ist er durch.
                let held = distance(&o, foot(&app));
                assert!(held > 0.29, "{name}: {held}");
                assert_eq!(state(&app, &o).0, 0.0, "{name}: am Ende zu");
            }
        }
    }
}

/// Die Bäckerei öffnet sich von selbst, für den Spieler wie für alle.
#[test]
fn ladentuer_geht_von_selbst_auf() {
    let mut app = night();
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    sim.run_until(SimTime::at(1, 10, 30), true);
    let o = door(&app, "sidewalk_d", "bakery_shop");
    let (street, shop) = match o.a_key.as_str() {
        "sidewalk_d" => (o.a, o.b),
        _ => (o.b, o.a),
    };
    let goal = beside(&o, shop, 2.0, 0.0);
    put(&mut app, beside(&o, street, 2.0, 0.0), goal);
    frames(&mut app, 5);
    walk(&mut app, 100);
    assert!(foot(&app).distance(goal) < 1.0, "{}", foot(&app));
    assert_eq!(state(&app, &o), (1.0, false));
    assert_eq!(*aim(&app), Aim::Nothing);
}

/// Rennt er auf eine offene Tür zu, während sie zugeht, kommt er durch, oder die Tür hält ihn
/// auf. Das Blatt trifft ihn in keinem Fall, von beiden Seiten.
#[test]
fn zugehende_tuer_trifft_niemanden() {
    let mut app = night();
    let o = door(&app, "a_flat_2_room", "a_stairs_0");
    let (mut through, mut stopped) = (0, 0);
    for opened_from in [o.a, o.b] {
        for (here, there) in [(o.a, o.b), (o.b, o.a)] {
            for delay in 0..20 {
                let name = format!("auf aus {opened_from:?}, aus {here:?}, nach {delay} Bildern");
                put(&mut app, beside(&o, opened_from, 1.0, 0.0), Vec3::ZERO);
                frames(&mut app, 3);
                handle(&mut app, &o, opened_from, true);
                frames(&mut app, 20);
                let start = beside(&o, here, 1.8, 0.0);
                put(&mut app, start, beside(&o, there, 3.0, 0.0));
                frames(&mut app, 3);
                key(&mut app, KeyCode::ShiftLeft, true);
                key(&mut app, KeyCode::KeyW, true);
                for frame in 0..60 {
                    if frame == 2 * delay {
                        handle(&mut app, &o, here, false);
                    }
                    let before = foot(&app);
                    app.update();
                    let eye = foot(&app) + Vec3::Y * EYE_HEIGHT;
                    let occluders = app.world().resource::<Occluders>();
                    let mut ways = [Vec3::X, Vec3::Z].into_iter().map(|d| d * 0.05);
                    let near = ways.any(|d| occluders.door_between(eye - d, eye + d, None));
                    assert!(!near, "{name}, Bild {frame}");
                    // Bei 60 Hz höchstens zwei Schritte je Bild: Niemand wird geschoben.
                    let way = foot(&app).distance(before);
                    assert!(way <= 2.0 * 3.75 / 64.0 + 0.001, "{name}: {way} m");
                }
                key(&mut app, KeyCode::KeyW, false);
                key(&mut app, KeyCode::ShiftLeft, false);
                frames(&mut app, 20);
                let layout = &app.world().resource::<Content>().layout;
                let at = foot(&app).to_array().map(|m| meters_to_mm(f64::from(m)));
                let done = layout.place_at_mm(at) == Some(there);
                assert!(
                    done || distance(&o, foot(&app)) > 0.29,
                    "{name}: in der Tür"
                );
                (through, stopped) = (through + u32::from(done), stopped + u32::from(!done));
            }
        }
    }
    assert!(
        through > 5 && stopped > 5,
        "{through} durch, {stopped} nicht"
    );
}
