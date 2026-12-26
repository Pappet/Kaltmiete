//! Auswahl und Hysterese ohne Bevy, der Tausch durch die App mit der Mini-Figur. Die hat voll
//! zwei Dreiecke, in der mittleren Stufe nur das rote am Rumpf und in der groben nur das
//! weiße am Arm.

use std::collections::{BTreeMap, BTreeSet};

use bevy::camera::visibility::SetViewVisibility;
use bevy::ecs::change_detection::Tick;
use bevy::mesh::{VertexAttributeValues, skinning::SkinnedMesh};
use city_core::{AgentId, SimTime, TimeScale};

use super::*;
use crate::bridge::{BridgeSet, CurrentScene};
use crate::camera::{CamPoint, FlyCam, Follow};
use crate::figures::FigureSet;
use crate::figures::cost::tests::{Counted, counting};
use crate::figures::show::FigurePart;
use crate::figures::tests::{resting_set, set_without_parts};
use crate::glide;
use crate::graybox::ViewCut;
use crate::light::tests::town_of;
use crate::models::ModelSet;
use Level::{Coarse, Full, Middle};

/// Ohne Bild davor zählt allein die Entfernung, die Grenze selbst gehört zur feineren.
#[test]
fn stufe_aus_der_entfernung() {
    for (distance, want) in [
        (0.0, Full),
        (7.3, Full),
        (8.0, Full),
        (8.01, Middle),
        (23.0, Middle),
        (25.0, Middle),
        (25.01, Coarse),
        (400.0, Coarse),
    ] {
        assert_eq!(level(None, distance), want, "{distance} m");
    }
}

/// Gröber wird es an der Grenze, feiner erst 10 % näher.
#[test]
fn zurueck_erst_zehn_prozent_naeher() {
    for (last, distance, want) in [
        (Full, 8.0, Full),
        (Full, 8.01, Middle),
        (Middle, 7.21, Middle),
        (Middle, 7.19, Full),
        (Middle, 25.0, Middle),
        (Middle, 25.01, Coarse),
        (Coarse, 22.51, Coarse),
        (Coarse, 22.49, Middle),
        // Sprünge der Kamera gehen auch über zwei Stufen.
        (Full, 30.0, Coarse),
        (Coarse, 7.21, Middle),
        (Coarse, 7.19, Full),
    ] {
        assert_eq!(level(Some(last), distance), want, "{last:?}, {distance} m");
    }
}

/// Hin und zurück wechselt die Stufe je Grenze einmal, auch wenn die Entfernung unterwegs um
/// ein paar Zentimeter schwankt.
#[test]
fn an_der_grenze_flackert_nichts() {
    let way = (0..=3_000).chain((0..3_000).rev());
    let (mut last, mut changes) = (None, Vec::new());
    for (i, cm) in way.enumerate() {
        let distance = cm as f32 / 100.0 + [0.2, -0.2][i % 2];
        let next = level(last, distance);
        if last != Some(next) {
            changes.push(next);
        }
        last = Some(next);
    }
    assert_eq!(changes, [Full, Middle, Coarse, Middle, Full]);
}

/// Was zu einer Figur gehört. Von Bild zu Bild darf sich davon nur das Mesh ändern.
#[derive(Clone, Debug, PartialEq)]
struct Kept {
    body: Entity,
    joints: Vec<Entity>,
    bones: Vec<Transform>,
    at: Transform,
    material: Handle<StandardMaterial>,
    shadow: Handle<Mesh>,
    visible: Visibility,
}

#[derive(Clone, Debug)]
struct Seen {
    kept: Kept,
    levels: Levels,
    mesh: Handle<Mesh>,
    triangles: Triangles,
    changed: Tick,
}

impl Seen {
    fn middle(&self) -> Vec3 {
        self.kept.at.translation + Vec3::Y * (CAPSULE_HEIGHT / 2.0)
    }
}

fn figures(app: &mut App) -> BTreeMap<AgentId, Seen> {
    let world = app.world_mut();
    let mut roots = world.query::<(&FigureRoot, &Transform, &Visibility, &Children)>();
    let part = |children: &Children, which| {
        let mut parts = children.iter();
        parts.find(|&e| world.get::<FigurePart>(e) == Some(&which))
    };
    let mut out = BTreeMap::new();
    for (root, at, visible, children) in roots.iter(world) {
        let body = part(children, FigurePart::Body).unwrap();
        let shadow = part(children, FigurePart::Shadow).unwrap();
        let joints = world.get::<SkinnedMesh>(body).unwrap().joints.clone();
        let mesh = world.entity(body).get_ref::<Mesh3d>().unwrap();
        let bones = joints.iter().map(|&e| *world.get(e).unwrap()).collect();
        let material = world.get::<MeshMaterial3d<StandardMaterial>>(body);
        let seen = Seen {
            kept: Kept {
                body,
                joints,
                bones,
                at: *at,
                material: material.unwrap().0.clone(),
                shadow: world.get::<Mesh3d>(shadow).unwrap().0.clone(),
                visible: *visible,
            },
            levels: world.get::<Levels>(body).unwrap().clone(),
            mesh: mesh.0.clone(),
            triangles: *world.get(body).unwrap(),
            changed: mesh.last_changed(),
        };
        out.insert(root.agent, seen);
    }
    out
}

fn aim(app: &mut App, eye: Vec3, at: Vec3) {
    let point = CamPoint::looking(eye, at);
    let world = app.world_mut();
    let mut cams = world.query::<(&mut FlyCam, &mut Transform)>();
    let (mut cam, mut place) = cams.single_mut(world).unwrap();
    (*cam, *place) = (FlyCam::new(&point), point.transform());
}

/// `mini` in der Nacht, nach dem ersten Bild.
fn night(set: FigureSet) -> App {
    let at = SimTime::at(1, 2, 0);
    town_of(at, TimeScale::X1, |_| ModelSet::default(), set)
}

/// `mini` in der Nacht, die Zeit steht. Dazu die Körpermitten aller Figuren.
fn asleep() -> (App, Vec<Vec3>) {
    let mut app = night(resting_set());
    counting(&mut app);
    app.world_mut().resource_mut::<ViewCut>().floor = None;
    // Alle im Bild, damit jeder seine Pose bekommt.
    let middle = Vec3::new(40.0, 0.0, 10.0);
    aim(&mut app, middle + Vec3::new(0.0, 400.0, 50.0), middle);
    for _ in 0..3 {
        app.update();
    }
    app.world_mut().resource_mut::<Clockwork>().paused = true;
    app.update();
    let middles = figures(&mut app).values().map(Seen::middle).collect();
    (app, middles)
}

/// Fliegt die Kamera an den Schlafenden vorbei, wechselt nur das Mesh, und das in dem Bild, in
/// dem die Entfernung es verlangt. Skelett, Knochen, Material, Schattenform und
/// Sichtbarkeit bleiben: Es gibt kein Bild ohne Figur und keines in Ruhepose. Wer seine
/// Stufe behält, dessen Mesh rührt niemand an.
#[test]
fn wechsel_tauscht_nur_das_mesh() {
    let (mut app, middles) = asleep();
    let mut before = figures(&mut app);
    let first = before.clone();
    let turned = |f: &Seen| f.kept.bones[0].rotation != Quat::IDENTITY;
    assert!(before.values().filter(|f| turned(f)).count() > 10);
    let start = middles[0] + Vec3::X * 0.3;
    let mut switches = BTreeSet::new();
    for i in (0..=80).chain((0..80).rev()) {
        let eye = start + Vec3::X * 0.5 * i as f32;
        aim(&mut app, eye, middles[0]);
        app.update();
        let now = figures(&mut app);
        assert_eq!(now.len(), first.len());
        for ((agent, f), middle) in now.iter().zip(&middles) {
            let old = &before[agent];
            assert_eq!(f.kept, first[agent].kept, "{agent:?}");
            let want = level(old.levels.shown, eye.distance(*middle));
            assert_eq!(f.levels.shown, Some(want), "{agent:?}");
            let (mesh, triangles) = &f.levels.parts[want as usize];
            assert_eq!((&f.mesh, &f.triangles), (mesh, triangles), "{agent:?}");
            let same = old.levels.shown == Some(want);
            assert_eq!(f.changed == old.changed, same, "{agent:?}");
            if !same {
                switches.insert((old.levels.shown.unwrap(), want));
            }
        }
        before = now;
    }
    // Der erste Schritt kommt aus 400 m Höhe.
    for pair in [
        (Coarse, Full),
        (Full, Middle),
        (Middle, Coarse),
        (Coarse, Middle),
        (Middle, Full),
    ] {
        assert!(switches.contains(&pair), "{pair:?} fehlt in {switches:?}");
    }
    // Jede Stufe hat ihr eigenes Mesh, und die Schattenform ist keine davon.
    for f in before.values() {
        let mut ids: BTreeSet<_> = f.levels.parts.iter().map(|(m, _)| m.id()).collect();
        ids.insert(f.kept.shadow.id());
        assert_eq!(ids.len(), 4);
    }
}

/// Zwischen 7,2 und 8 m hängt die Stufe im Spiel davon ab, woher die Kamera kam, in
/// Aufnahmen nicht.
#[test]
fn aufnahmen_kennen_kein_bild_davor() {
    let (mut app, middles) = asleep();
    let who = *figures(&mut app).keys().next().unwrap();
    for (held, want) in [(false, [Full, Middle]), (true, [Full, Full])] {
        app.world_mut().resource_mut::<Clockwork>().held = held;
        let found = [1.0, 15.0].map(|from| {
            for distance in [from, 7.6] {
                aim(&mut app, middles[0] + Vec3::X * distance, middles[0]);
                app.update();
            }
            figures(&mut app)[&who].levels.shown.unwrap()
        });
        assert_eq!(found, want, "Aufnahme: {held}");
    }
}

/// Stufen aller Figuren. Sie müssen zu dem Platz gehören, an dem Kamera und Figur im letzten
/// Bild standen. Nur für Aufnahmen und das erste Bild: Sonst zählt auch das davor.
#[track_caller]
fn fitting(app: &mut App) -> BTreeMap<AgentId, Level> {
    let world = app.world_mut();
    let mut cams = world.query_filtered::<&Transform, With<FlyCam>>();
    let eye = cams.single(world).unwrap().translation;
    let mut out = BTreeMap::new();
    for (agent, f) in figures(app) {
        let want = level(None, eye.distance(f.middle()));
        assert_eq!(f.levels.shown, Some(want), "{agent:?}");
        let (mesh, triangles) = &f.levels.parts[want as usize];
        assert_eq!((&f.mesh, &f.triangles), (mesh, triangles), "{agent:?}");
        out.insert(agent, want);
    }
    out
}

/// Wer neu erscheint, hat gleich die Stufe zu seinem Platz.
#[test]
fn neue_figur_hat_sofort_ihre_stufe() {
    let first = fitting(&mut night(resting_set()));
    assert!(first.len() > 10 && first.values().all(|l| *l == Coarse));
}

/// Um so viele Meter sind alle Bewohner in der Szene versetzt.
#[derive(Resource)]
struct Leap(f32);

/// Springt eine Figur, zählt schon in diesem Bild ihr neuer Platz.
#[test]
fn versetzte_figur_hat_sofort_ihre_stufe() {
    let (mut app, middles) = asleep();
    let who = *figures(&mut app).keys().next().unwrap();
    app.world_mut().resource_mut::<Clockwork>().held = true;
    let leap = |by: Res<Leap>, mut scene: ResMut<CurrentScene>| {
        for v in &mut scene.0.agents {
            v.position.x += by.0;
        }
    };
    app.add_systems(Update, leap.in_set(BridgeSet::Scene).after(glide::soften));
    aim(&mut app, middles[0] + Vec3::X, middles[0]);
    for (by, want) in [(0.0, Full), (15.0, Middle), (60.0, Coarse), (0.0, Full)] {
        app.insert_resource(Leap(by));
        app.update();
        assert_eq!(fitting(&mut app)[&who], want, "{by} m versetzt");
    }
}

/// Springt die Kamera, zählt schon in diesem Bild ihr neuer Platz. Gestellt wird sie von der
/// Folgekamera, nicht vom Test.
#[test]
fn nach_einem_kamerasprung_passt_die_stufe_sofort() {
    let (mut app, _) = asleep();
    let who = *figures(&mut app).keys().next().unwrap();
    app.world_mut().resource_mut::<Clockwork>().held = true;
    for (away, want) in [(3.0, Full), (15.0, Middle), (60.0, Coarse), (3.0, Full)] {
        app.insert_resource(Follow {
            agent: Some(who),
            offset: Vec3::new(away, 1.0, 0.0),
            auto_floor: false,
        });
        app.update();
        assert_eq!(fitting(&mut app)[&who], want, "Kamera in {away} m");
    }
}

/// Was gezeichnet wird, wenn der Datei Stufen fehlen. Erkannt an der Mini-Figur selbst, nicht
/// daran, was [`Levels`] über sie sagt.
#[test]
fn datei_ohne_stufe_zeichnet_die_feinere() {
    for (gone, want) in [
        (&[][..], [Full, Middle, Coarse]),
        (&["lod1"], [Full, Full, Coarse]),
        (&["lod2"], [Full, Middle, Middle]),
        (&["lod1", "lod2"], [Full, Full, Full]),
    ] {
        let mut app = night(set_without_parts(gone));
        app.world_mut().resource_mut::<Clockwork>().paused = true;
        app.update();
        let (who, seen) = figures(&mut app).pop_first().unwrap();
        let drawn = [4.0, 15.0, 30.0].map(|distance| {
            aim(&mut app, seen.middle() + Vec3::X * distance, seen.middle());
            app.update();
            let f = &figures(&mut app)[&who];
            let mesh = app.world().resource::<Assets<Mesh>>().get(&f.mesh).unwrap();
            let Some(VertexAttributeValues::Float32x4(colors)) =
                mesh.attribute(Mesh::ATTRIBUTE_COLOR)
            else {
                panic!("ohne Farben");
            };
            assert_eq!(colors.len(), 3 * f.triangles.0 as usize);
            let white = colors.iter().filter(|c| **c == [1.0; 4]).count();
            match (colors.len() - white, white) {
                (3, 3) => Full,
                (3, 0) => Middle,
                (0, 3) => Coarse,
                other => panic!("{other:?}"),
            }
        });
        assert_eq!(drawn, want, "ohne {gone:?}");
    }
}

/// Fehlt die mittlere Stufe, bleibt es bis 25 m beim Mesh der vollen, ohne dass Bevy ein
/// neues bekommt.
#[test]
fn fehlende_stufe_zeigt_die_feinere() {
    let mut meshes = Assets::<Mesh>::default();
    let mut part = |n| (meshes.add(Cuboid::default()), Triangles(n));
    let (full, coarse) = (part(5_000), part(600));
    let levels = Levels::new([full.clone(), full.clone(), coarse.clone()]);
    let mut app = App::new();
    app.insert_resource(Clockwork::new(TimeScale::X1))
        .init_resource::<PoseSpent>()
        .add_systems(Update, choose);
    let world = app.world_mut();
    let camera = world
        .spawn((Camera3d::default(), Transform::default()))
        .id();
    let agent = AgentId(1);
    let root = world.spawn((FigureRoot { agent }, Transform::default()));
    let root = root.id();
    let body = world.spawn((levels.bundle(), ChildOf(root))).id();
    let mut changes = Vec::new();
    let steps = [
        (4.0, &full),
        (15.0, &full),
        (30.0, &coarse),
        (15.0, &full),
        (4.0, &full),
    ];
    for (distance, want) in steps {
        let mut at = app.world_mut().get_mut::<Transform>(camera).unwrap();
        at.translation.x = distance;
        app.update();
        let mesh = app.world().entity(body).get_ref::<Mesh3d>().unwrap();
        assert_eq!(mesh.0, want.0, "{distance} m");
        assert_eq!(app.world().get::<Triangles>(body), Some(&want.1));
        changes.push(mesh.last_changed());
    }
    let same: Vec<bool> = changes.windows(2).map(|c| c[0] == c[1]).collect();
    assert_eq!(same, [true, false, false, true]);
}

/// Bevy braucht für alle Stufen dieselbe Pipeline, wenn sie dieselben Angaben je Ecke haben.
/// Sonst fehlte die Figur nach dem ersten Wechsel, bis die neue übersetzt ist.
#[test]
fn alle_stufen_haben_dieselben_angaben() {
    let (mut app, _) = asleep();
    let figures = figures(&mut app);
    let meshes = app.world().resource::<Assets<Mesh>>();
    for f in figures.values() {
        let layouts = f.levels.parts.each_ref().map(|(mesh, triangles)| {
            let mesh = meshes.get(mesh).unwrap();
            let indices = mesh.indices().unwrap();
            assert_eq!(indices.len(), 3 * triangles.0 as usize);
            let ids: Vec<_> = mesh.attributes().map(|(a, _)| (a.id, a.format)).collect();
            (
                ids,
                mesh.primitive_topology(),
                std::mem::discriminant(indices),
            )
        });
        assert!(layouts[0].0.iter().any(|a| a.0 == Mesh::ATTRIBUTE_UV_0.id));
        assert!(layouts[0] == layouts[1] && layouts[1] == layouts[2]);
    }
}

/// `--messen` zählt die Dreiecke der Stufen, die gezeichnet werden.
#[test]
fn gezaehlt_wird_die_gezeigte_stufe() {
    let (mut app, middles) = asleep();
    aim(&mut app, middles[0] + Vec3::X, middles[0]);
    app.update();
    let world = app.world_mut();
    let mut bodies = world.query::<(&FigurePart, &mut ViewVisibility)>();
    for (part, mut visible) in bodies.iter_mut(world) {
        if *part == FigurePart::Body {
            visible.set_visible();
        }
    }
    app.update();
    let figures = figures(&mut app);
    let shown = |level| {
        let all = figures.values();
        all.filter(|f| f.levels.shown == Some(level)).count() as u32
    };
    let (full, others) = (shown(Full), shown(Middle) + shown(Coarse));
    assert!(full > 0 && others > 0, "{full} voll, {others} gröber");
    let load = app.world().resource::<Counted>().0.unwrap();
    assert_eq!(load.drawn, full + others);
    assert_eq!(load.triangles, 2 * full + others);
}
