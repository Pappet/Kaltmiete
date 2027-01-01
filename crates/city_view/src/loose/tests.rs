//! Lose Gegenstände im Bild, im ganzen Spiel ohne Fenster.

use super::*;
use crate::aim::{Aim, AimHint};
use crate::bridge::Clockwork;
use crate::player::tests::frames;
use crate::player::{EYE_HEIGHT, Player};
use crate::reload::tests::{load, program, saved, sim};
use crate::saves::tests::TempDir;
use city_core::{SimTime, TimeScale};
use city_physics::prelude::walk::WalkState;
use std::collections::BTreeSet;

fn shown(app: &App) -> &BTreeMap<ItemId, Shown> {
    &app.world().resource::<LooseItems>().0
}

pub(crate) fn place(app: &App, key: &str) -> PlaceId {
    let (_, plan) = app.world().resource::<Content>().plan().unwrap();
    plan.place_id(key).unwrap()
}

/// Legt herrenlose Ware in die Mitte eines Raums.
pub(crate) fn put(app: &mut App, good: &str, key: &str) -> ItemId {
    let place = place(app, key);
    let mut sim = app.world_mut().resource_mut::<Sim>();
    let since = sim.0.now();
    sim.0.place_loose_for_test(good, None, place, since)
}

/// Im Bild liegt genau, was in der Simulation lose liegt, jedes an seiner Pose und mit allen
/// Teilen; sonst nichts.
pub(crate) fn assert_shows_the_sim(app: &mut App, what: &str) {
    let mut want = BTreeMap::new();
    for (id, item) in sim(app).world().resource::<Items>().iter() {
        if let ItemLocation::Loose { room, pose, .. } = item.location {
            want.insert(id, (item.good.clone(), room, pose));
        }
    }
    let now = shown(app).iter();
    let now = now.map(|(&id, s)| (id, (s.good.clone(), s.room, s.pose)));
    assert_eq!(now.collect::<BTreeMap<_, _>>(), want, "{what}");
    let parts: BTreeMap<Entity, Transform> = (shown(app).values())
        .flat_map(|s| s.parts.iter().map(|&p| (p, s.at)))
        .collect();
    let world = app.world_mut();
    let mut named = world.query::<(Entity, &Name, &Transform)>();
    let named = named.iter(world).filter(|(_, n, _)| n.starts_with("lose "));
    let drawn: BTreeMap<Entity, Transform> = named.map(|(e, _, at)| (e, *at)).collect();
    assert_eq!(drawn, parts, "{what}");
}

/// Spielstand, in dem schon etwas herumliegt.
pub(crate) fn played(dir: &TempDir) -> App {
    let path = saved(&dir.0, "tag_5_18_uhr", |_| {});
    let mut app = program(&dir.0);
    load(&mut app, &path);
    frames(&mut app, 3);
    app
}

fn lying(good: &str, pose: LoosePose, floor: i8, size: ItemSize) -> LooseItems {
    let size = plain_size(Some(size));
    let half = (size / 2.0).with_y(0.0);
    let item = Shown {
        good: good.to_owned(),
        room: PlaceId(1),
        pose,
        at: stand(pose, floor),
        hull: [-half, half.with_y(size.y)],
        parts: Vec::new(),
        fall: None,
    };
    LooseItems(BTreeMap::from([(ItemId(7), item)]))
}

/// Der Strahl trifft eine Flasche, auch knapp daneben, aber nicht weiter als die Wand davor.
/// Eine, die in einem Möbel steckt, verdeckt es nicht.
#[test]
fn fadenkreuz_trifft_auch_knapp_daneben() {
    let pose = LoosePose {
        x_cm: 100,
        y_cm: 200,
        yaw_deg: 30,
    };
    let items = lying("beer_empty", pose, 1, ItemSize::Small);
    let eye = Vec3::new(1.0, 3.0 + EYE_HEIGHT, 3.0);
    let at = |x: f32, y: f32| {
        let goal = Vec3::new(1.0 + x, 3.0 + y, 2.0);
        (Dir3::new(goal - eye).unwrap(), goal.distance(eye))
    };
    let hit = |x: f32, limit: f32| {
        let found = items.ahead(eye, at(x, 0.1).0, limit);
        found.map(|(id, good, _)| (id, good.to_owned()))
    };
    let bottle = Some((ItemId(7), "beer_empty".to_owned()));
    assert_eq!(hit(0.0, 2.0), bottle);
    assert_eq!(hit(0.07, 2.0), bottle, "knapp daneben");
    assert_eq!(hit(0.2, 2.0), None, "vorbei");
    let (_, away) = at(0.0, 0.1);
    assert_eq!(hit(0.0, away - 0.3), None, "Wand davor");
    // Der Strahl endet an einem Möbel im Rand um die Flasche, bevor er sie selbst erreicht.
    assert_eq!(hit(0.0, away - 0.1), None, "steckt im Möbel");
    let (_, _, far) = items.ahead(eye, at(0.0, 0.1).0, 2.0).unwrap();
    // Entfernt ist die Vorderseite: schräg von oben höchstens 9 cm vor der Mitte.
    assert!(far < away && away - far < 0.09, "{far} statt {away}");
}

/// Gleiche Gegenstände teilen sich draußen Mesh und Material, auch in verschiedenen Zonen.
/// Drinnen hat jeder Raum sein Licht. Im Obergeschoss stehen sie auf dessen Boden.
#[test]
fn viele_gleiche_teilen_sich_ein_mesh() {
    let dir = TempDir::new("lose-meshes");
    let mut app = program(&dir.0);
    let outside = ["sidewalk_a", "sidewalk_d"].map(|key| put(&mut app, "beer_empty", key));
    let inside = put(&mut app, "beer_empty", "a_flat_2_room");
    let other = put(&mut app, "water_empty", "sidewalk_a");
    let crate_up = put(&mut app, "beer_crate_empty", "a_flat_4_living");
    app.update();
    assert_shows_the_sim(&mut app, "nach dem Ablegen");
    let part = |id: ItemId| {
        let part = shown(&app)[&id].parts[0];
        let world = app.world();
        (
            world.get::<Mesh3d>(part).unwrap().0.id(),
            world
                .get::<MeshMaterial3d<StandardMaterial>>(part)
                .unwrap()
                .0
                .id(),
        )
    };
    assert_eq!(part(outside[0]), part(outside[1]));
    assert_ne!(part(outside[0]).0, part(inside).0, "anderes Licht");
    assert_eq!(part(outside[0]).1, part(inside).1);
    assert_ne!(part(outside[0]).0, part(other).0, "andere Größe");
    let floor = shown(&app)[&crate_up].at.translation.y;
    let meta = app.world().resource::<Content>().plan().unwrap().1;
    let want = f32::from(
        meta.place_meta(place(&app, "a_flat_4_living"))
            .unwrap()
            .floor,
    ) * 3.0;
    assert!(want > 0.0 && (floor - want).abs() < 1e-5, "{floor}");
    // Nur der Kasten wirft Schatten.
    let casts = |id: ItemId| {
        let part = shown(&app)[&id].parts[0];
        app.world().get::<NotShadowCaster>(part).is_none()
    };
    assert!(casts(crate_up) && !casts(inside));
}

/// Der Stockwerk-Schnitt und die Taste für Möbel gelten auch für Gegenstände, ob sie vor oder
/// nach dem Umschalten hingelegt wurden.
#[test]
fn schnitt_verbirgt_obere_stockwerke() {
    let dir = TempDir::new("lose-schnitt");
    let mut app = program(&dir.0);
    let visible = |app: &App, id: ItemId| {
        let part = shown(app)[&id].parts[0];
        *app.world().get::<Visibility>(part).unwrap() != Visibility::Hidden
    };
    app.add_systems(Update, furniture::apply_view);
    let up = put(&mut app, "beer_empty", "a_flat_4_living");
    let down = put(&mut app, "beer_empty", "a_flat_2_room");
    app.update();
    assert!(visible(&app, up) && visible(&app, down));
    app.world_mut().resource_mut::<ViewCut>().floor = Some(0);
    app.update();
    assert!(!visible(&app, up) && visible(&app, down));
    let later = put(&mut app, "beer_empty", "a_flat_4_living");
    app.update();
    assert!(!visible(&app, later));
}

/// Bei jedem Tempo zeigt jedes Bild den Stand der Simulation, und was liegen bleibt, behält
/// seine Teile: Es blinkt nicht. Auch nach einem Sprung um einen Tag stimmt das erste Bild.
#[test]
fn bei_jedem_tempo_und_nach_einem_sprung() {
    let dir = TempDir::new("lose-tempo");
    let mut app = played(&dir);
    for key in ["sidewalk_a", "main_street_west", "sidewalk_d"] {
        put(&mut app, "beer_empty", key);
    }
    let (mut came, mut went) = (0, 0);
    for scale in [
        TimeScale::X1,
        TimeScale::X5,
        TimeScale::X20,
        TimeScale::X120,
    ] {
        app.world_mut().resource_mut::<Clockwork>().request = Some(scale);
        for frame in 0..240 {
            let keys = |app: &App| -> BTreeMap<ItemId, (LoosePose, Vec<Entity>)> {
                let all = shown(app).iter();
                all.map(|(&id, s)| (id, (s.pose, s.parts.clone())))
                    .collect()
            };
            let before = keys(&app);
            app.update();
            assert_shows_the_sim(&mut app, &format!("{scale:?}, Bild {frame}"));
            let after = keys(&app);
            for (id, (pose, parts)) in &before {
                if let Some((_, kept)) = after.get(id).filter(|(now, _)| now == pose) {
                    assert_eq!(parts, kept, "{id} neu gebaut");
                }
            }
            let ids = |m: &BTreeMap<ItemId, _>| m.keys().copied().collect::<BTreeSet<_>>();
            came += ids(&after).difference(&ids(&before)).count();
            went += ids(&before).difference(&ids(&after)).count();
        }
    }
    assert!(came + went > 0, "nichts hat sich bewegt");
    let mut world = app.world_mut().resource_mut::<Sim>();
    let next = world.0.now() + SimTime::TICKS_PER_DAY;
    world.0.run_until(next, true);
    app.update();
    assert_shows_the_sim(&mut app, "nach einem Tag");
}

/// Ein Blick auf die Flasche nennt ihren Namen, daneben nicht.
#[test]
fn fadenkreuz_nennt_den_gegenstand() {
    let dir = TempDir::new("lose-blick");
    let mut app = played(&dir);
    let id = put(&mut app, "beer_empty", "a_flat_2_room");
    app.update();
    let at = shown(&app)[&id].at.translation;
    let foot = at + Vec3::new(0.0, 0.0, 0.8);
    let look = |app: &mut App, goal: Vec3| {
        let dir = goal - foot - Vec3::Y * EYE_HEIGHT;
        let mut player = app.world_mut().resource_mut::<Player>();
        player.walk = WalkState::at(foot);
        player.prev = foot;
        player.yaw = (-dir.x).atan2(-dir.z).to_degrees();
        player.pitch = dir.y.atan2(dir.xz().length()).to_degrees();
        frames(app, 2);
        app.world().resource::<Aim>().clone()
    };
    let bottle = Aim::Item {
        item: id,
        good: "beer_empty".into(),
    };
    assert_eq!(look(&mut app, at + Vec3::Y * 0.1), bottle);
    let world = app.world_mut();
    for text in world.query_filtered::<&Text, With<AimHint>>().iter(world) {
        assert_eq!(text.0, "Leere Bierflasche · 0,08 € Pfand");
    }
    assert_ne!(look(&mut app, at + Vec3::new(0.4, 0.0, 0.0)), bottle);
}
