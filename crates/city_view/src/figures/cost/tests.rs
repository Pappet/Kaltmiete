//! Alle mit der Mini-Figur, ohne Dateien und ohne Grafikkarte: Was im Bild ist, setzen die
//! Tests selbst.

use super::*;
use bevy::animation::AnimationPlugin;
use bevy::camera::visibility::SetViewVisibility;
use city_core::{SimTime, TimeScale};

use crate::figures::show::{FigureRoot, Figures};
use crate::figures::tests::mini_set;
use crate::graybox::ViewCut;
use crate::light::tests::{town_of, town_with};
use crate::models::ModelSet;

/// Was [`FigureCost`] am Ende des letzten Bilds gezählt hat.
#[derive(Resource, Default)]
pub(crate) struct Counted(pub Option<FigureLoad>);

pub(crate) fn counting(app: &mut App) {
    let count = |cost: FigureCost, mut out: ResMut<Counted>| out.0 = cost.load();
    app.init_resource::<Counted>().add_systems(Last, count);
    // Das macht sonst Bevys Plugin, das der Test-App fehlt.
    type Fresh = (With<FigurePart>, Without<ViewVisibility>);
    app.add_systems(
        PostUpdate,
        |mut commands: Commands, fresh: Query<Entity, Fresh>| {
            for part in &fresh {
                commands.entity(part).insert(ViewVisibility::HIDDEN);
            }
        },
    );
}

/// Zeigt die ersten `count` Teile dieser Art, die anderen nicht.
fn show(app: &mut App, which: FigurePart, count: usize) {
    let world = app.world_mut();
    let mut parts = world.query::<(Entity, &FigurePart)>();
    let parts = parts.iter(world).filter(|(_, p)| **p == which);
    let parts: Vec<_> = parts.map(|(e, _)| e).collect();
    assert!(parts.len() > count);
    for (i, part) in parts.into_iter().enumerate() {
        world.entity_mut(part).insert(ViewVisibility::HIDDEN);
        if i < count {
            world.get_mut::<ViewVisibility>(part).unwrap().set_visible();
        }
    }
}

#[test]
fn zaehlt_gezeichnete_und_bewegte() {
    // Es steht die Simulation: Niemand kommt zwischen den Bildern dazu.
    let mut app = town_of(
        SimTime::at(1, 6, 25),
        TimeScale::X1,
        |_| ModelSet::default(),
        mini_set(),
    );
    counting(&mut app);
    app.world_mut()
        .resource_mut::<crate::bridge::Clockwork>()
        .paused = true;
    let next = |app: &mut App| {
        app.update();
        app.world().resource::<Counted>().0.unwrap()
    };
    // Sind alle Figuren neu, zählt nur, wen Bevy gleich ausgewertet hat: wer nicht hinter
    // dem Schnitt entsteht.
    next(&mut app);
    let world = app.world_mut();
    let mut roots = world.query_filtered::<Entity, With<FigureRoot>>();
    let old: Vec<_> = roots.iter(world).collect();
    old.iter()
        .for_each(|&root| world.entity_mut(root).despawn());
    world.insert_resource(Figures::default());
    world.resource_mut::<ViewCut>().floor = Some(0);
    let load = next(&mut app);
    let new = roots.iter(app.world()).count();
    assert!(new == old.len() && new > 5, "{new}");
    let mut players = app.world_mut().query::<&AnimationPlayer>();
    let players = players.iter(app.world());
    let active = players.filter(|p| p.playing_animations().count() > 0);
    let active = active.count();
    assert_eq!(load.animated as usize, active, "{load:?}");
    assert!(active > 0 && active < new, "{active}");

    // Es steht die Zeit, also bleibt danach jede Pose.
    app.world_mut().resource_mut::<ViewCut>().floor = None;
    next(&mut app);
    show(&mut app, FigurePart::Body, 0);
    show(&mut app, FigurePart::Shadow, 0);
    let load = next(&mut app);
    assert_eq!((load.drawn, load.animated), (0, 0), "{load:?}");
    assert!(load.pose > Duration::ZERO, "{load:?}");

    show(&mut app, FigurePart::Body, 3);
    show(&mut app, FigurePart::Shadow, 5);
    let load = next(&mut app);
    // Von so weit oben hat die Mini-Figur ein Dreieck, im Schatten auch.
    assert_eq!((load.drawn, load.triangles), (3, 3), "{load:?}");
    assert_eq!((load.shadow_triangles, load.animated), (5, 0), "{load:?}");

    // Zwei Figuren bewegen je beide Knochen, keine wird deshalb doppelt gezählt.
    let world = app.world_mut();
    let mut skins = world.query::<(&FigurePart, &SkinnedMesh)>();
    let skins = skins.iter(world).filter(|(p, _)| **p == FigurePart::Body);
    let bones: Vec<_> = skins.take(2).flat_map(|(_, s)| s.joints.clone()).collect();
    assert_eq!(bones.len(), 4);
    for bone in bones {
        let mut at = world.get_mut::<Transform>(bone).unwrap();
        at.translation.x += 0.1;
    }
    assert_eq!(next(&mut app).animated, 2);
    assert_eq!(next(&mut app).animated, 0);

    // Verschiebt sich die ganze Figur, bewegt sich kein Knochen.
    let world = app.world_mut();
    let mut roots = world.query_filtered::<&mut Transform, With<FigureRoot>>();
    roots.iter_mut(world).for_each(|mut at| at.set_changed());
    assert_eq!(next(&mut app).animated, 0);
}

/// Sind alle Bewohner Kapseln, gibt es nichts zu zählen.
#[test]
fn kapseln_kosten_nichts() {
    let mut app = town_with(SimTime::at(1, 6, 25), TimeScale::X1, |_| {
        ModelSet::default()
    });
    app.world_mut().remove_resource::<FigureSet>();
    app.world_mut().remove_resource::<PoseSpent>();
    counting(&mut app);
    time_animation(&mut app);
    app.update();
    assert_eq!(app.world().resource::<Counted>().0, None);
}

/// Bevys Animation zählt zur Posenzeit, in jedem Bild neu und nur, wenn es etwas zu
/// bewegen gibt.
#[test]
fn bevys_animation_zaehlt_mit() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), AnimationPlugin))
        .init_resource::<PoseSpent>()
        .init_resource::<FigureSet>();
    counting(&mut app);
    time_animation(&mut app);
    let part = || std::thread::sleep(Duration::from_millis(20));
    app.add_systems(PostUpdate, part.in_set(AnimationSystems));
    // Was davor oder danach läuft, zählt nicht. Verglichen wird mit der Zeit dazwischen,
    // nicht mit einer festen Grenze: Auf einer vollen Maschine dauert alles länger.
    #[derive(Resource)]
    struct Between(Instant, Duration);
    app.insert_resource(Between(Instant::now(), Duration::ZERO));
    app.add_systems(Update, |mut between: ResMut<Between>| {
        std::thread::sleep(Duration::from_millis(50));
        between.0 = Instant::now();
    });
    app.add_systems(First, || std::thread::sleep(Duration::from_millis(50)));
    let after = |mut between: ResMut<Between>| {
        between.1 = between.0.elapsed();
        std::thread::sleep(Duration::from_millis(50));
    };
    app.add_systems(PostUpdate, after.in_set(TransformSystems::Propagate));
    let next = |app: &mut App| {
        app.update();
        let between = app.world().resource::<Between>().1;
        (app.world().resource::<Counted>().0.unwrap().pose, between)
    };
    assert_eq!(next(&mut app).0, Duration::ZERO);
    let player = app.world_mut().spawn(AnimationPlayer::default()).id();
    for _ in 0..3 {
        let (pose, between) = next(&mut app);
        assert!(pose >= Duration::from_millis(20), "{pose:?}");
        assert!(pose <= between, "{pose:?} von {between:?}");
    }
    app.world_mut().despawn(player);
    assert_eq!(next(&mut app).0, Duration::ZERO);
}
