//! Durch die App mit der Mini-Figur aus den Tests des Lesers, ohne Dateien und ohne
//! Grafikkarte.
//!
//! In jedem ihrer Clips dreht sich der Arm in 1 s gleichmäßig von 0 auf 120°. Am Winkel
//! liest man also ab, wie weit der Clip ist.

use std::collections::BTreeSet;
use std::sync::Arc;

use bevy::mesh::skinning::SkinnedMesh;
use city_content::Registry;
use city_core::Vec3 as SimVec3;
use city_core::{SimTime, TimeScale};
use city_graybox::furnish_registry;
use city_nav_grid::GridBackend;
use city_scene::{Posture, Scene};
use city_sim::SimWorld;

use super::*;
use crate::agents::{Body, CAPSULE_RADIUS};
use crate::bridge::Content;
use crate::camera::{CamPoint, FlyCam};
use crate::figures::acts::Clip as ActClip;
use crate::figures::cost::tests::{Counted, counting};
use crate::figures::seats::Stance;
use crate::figures::show::{FigurePart, FigureRoot};
use crate::figures::tests::{mini_set, older_set, resting_set};
use crate::graybox::ViewCut;
use crate::light::tests::{town_of, town_swapped};
use crate::models::{ModelSet, tests::solid_set};

/// Kennwerte der Mini-Clips, für Männer und Frauen gleich.
const WALK_STRIDE: f32 = 1.355;
const LEG: f32 = 1.042;

/// Von weit oben, so sieht die Kamera das ganze Viertel.
pub(crate) fn from_above(app: &mut App) {
    app.world_mut().resource_mut::<ViewCut>().floor = None;
    let middle = Vec3::new(40.0, 0.0, 10.0);
    aim(
        app,
        CamPoint::looking(middle + Vec3::new(0.0, 400.0, 50.0), middle),
    );
}

fn aim(app: &mut App, point: CamPoint) {
    let world = app.world_mut();
    let mut cams = world.query::<(&mut FlyCam, &mut Transform)>();
    let (mut cam, mut at) = cams.single_mut(world).unwrap();
    (*cam, *at) = (FlyCam::new(&point), point.transform());
}

/// Über dem Viertel, mit Blick in den Himmel.
fn look_away(app: &mut App) {
    let above = Vec3::new(40.0, 400.0, 60.0);
    aim(
        app,
        CamPoint::looking(above, above + Vec3::new(0.0, 5.0, -1.0)),
    );
}

/// `mini` mit Mini-Figuren, alle im Blick.
fn town(at: SimTime, scale: TimeScale) -> App {
    let mut app = town_of(at, scale, |_| ModelSet::default(), mini_set());
    from_above(&mut app);
    counting(&mut app);
    app
}

/// Wie viele Figuren Bevy in diesem Bild ausgewertet hat.
fn animated(app: &App) -> usize {
    app.world().resource::<Counted>().0.unwrap().animated as usize
}

fn clock(app: &mut App) -> Mut<'_, Clockwork> {
    app.world_mut().resource_mut::<Clockwork>()
}

fn scene(world: &World) -> &Scene {
    &world.resource::<CurrentScene>().0
}

/// Die Szene, wie `city_scene` sie liefert, ohne Platz und Gleiten.
fn raw(world: &World) -> Scene {
    let (sim, clock) = (world.resource::<Sim>(), world.resource::<Clockwork>());
    CurrentScene::at(&sim.0, world.resource::<Content>(), clock.fraction()).0
}

/// Alles, was man von einer Figur sieht: Lage und beide Knochen.
#[derive(Clone, Debug, PartialEq)]
struct Look {
    at: Transform,
    bones: Vec<Transform>,
    /// Zahl der Clips, die Bevy gerade auswertet.
    clips: usize,
    /// Alle davon sind angehalten.
    paused: bool,
    want: Option<Pose>,
}

/// Wie weit der Clip nach [`Look::seconds`] ist. Im Knien hält der Arm der Testfigur still, um
/// 90° gekippt.
fn arm_seconds(play: Play) -> f32 {
    match play.clip {
        Clip::Act(ActClip::Kneel) => 90.0 / 120.0,
        _ => play.seconds,
    }
}

impl Look {
    /// Wie weit der Clip ist, abgelesen am Arm.
    fn seconds(&self) -> f32 {
        // `angle_between` ist bei kleinen Winkeln zu ungenau.
        let turn = self.bones[1].rotation;
        2.0 * turn.z.atan2(turn.w) / 120_f32.to_radians()
    }

    fn limbs(&self) -> (Transform, &[Transform]) {
        (self.at, &self.bones)
    }
}

fn looks(app: &mut App) -> BTreeMap<AgentId, Look> {
    let world = app.world_mut();
    let mut skins = world.query::<(&FigurePart, &SkinnedMesh, &ChildOf)>();
    let mut roots = world.query::<(&FigureRoot, &Transform, &AnimationPlayer, &Puppet)>();
    let mut out = BTreeMap::new();
    for (part, skin, above) in skins.iter(world) {
        if *part != FigurePart::Body {
            continue;
        }
        let (root, at, player, puppet) = roots.get(world, above.parent()).unwrap();
        let bones = skin.joints.iter();
        let look = Look {
            at: *at,
            bones: bones.map(|&b| *world.get(b).unwrap()).collect(),
            clips: player.playing_animations().count(),
            paused: player.all_paused(),
            want: puppet.want,
        };
        out.insert(root.agent, look);
    }
    out
}

/// In der Pause steht alles, auch wer gerade gleitet oder überblendet, und niemand wird
/// mehr ausgewertet. Danach geht es ohne Sprung weiter.
#[test]
fn pause_haelt_knochen_und_koerper_an() {
    let (mut gliding, mut blending) = (0, 0);
    for scale in [TimeScale::X1, TimeScale::X5] {
        let mut app = town(SimTime::at(1, 6, 25), scale);
        for _ in 0..6 {
            // Bis zu einem Bild, in dem jemand überblendet (1×) oder gleitet (5×).
            let mut before = BTreeMap::new();
            for frame in 0..2_000 {
                app.update();
                before = looks(&mut app);
                let glide = app.world().resource::<Glide>();
                let agents = scene(app.world()).agents.iter();
                let glides = agents.filter(|v| glide.way(v.agent).is_some()).count();
                let fades = |l: &&Look| l.want.is_some_and(|p| p.fading.is_some());
                let fades = before.values().filter(fades).count();
                let busy = if scale == TimeScale::X1 {
                    fades
                } else {
                    glides
                };
                if frame > 40 && busy > 0 {
                    (gliding, blending) = (gliding + glides, blending + fades);
                    break;
                }
            }
            clock(&mut app).paused = true;
            for _ in 0..30 {
                app.update();
                let now = looks(&mut app);
                assert_eq!(now.len(), before.len());
                for (agent, look) in &now {
                    assert_eq!(look.limbs(), before[agent].limbs(), "{agent:?}");
                    assert_eq!(look.clips, 0, "{agent:?}");
                }
                assert_eq!(animated(&app), 0);
            }
            clock(&mut app).paused = false;
            app.update();
            for (agent, look) in &looks(&mut app) {
                let Some(old) = before.get(agent) else {
                    continue;
                };
                // Beim Gleiten sind es bis zu 6,75 m in 0,25 s.
                let step = look.at.translation.distance(old.at.translation);
                assert!(step < 0.7, "{agent:?}: {step} m");
            }
        }
    }
    println!("{gliding} mal mitten im Gleiten, {blending} mal im Überblenden");
    assert!(gliding >= 6 && blending >= 6);
}

/// Ab 20× gibt es je Haltung nur ein Bild. Bevy wertet es einmal aus; danach laufen keine
/// Clips mehr, und die Knochen bleiben genau so.
#[test]
fn feste_posen_werden_einmal_gesetzt() {
    for scale in [TimeScale::X20, TimeScale::X120] {
        let mut app = town(SimTime::at(1, 6, 25), scale);
        app.update();
        let mut poses: BTreeMap<AgentId, Vec<Transform>> = BTreeMap::new();
        let (mut last, mut evaluated, mut rests, mut frames) = (looks(&mut app), 0, 0, 0);
        for _ in 0..600 {
            app.update();
            let now = looks(&mut app);
            let set = now.values().filter(|l| l.clips > 0).count();
            assert_eq!(animated(&app), set, "gezählt und wirklich ausgewertet");
            evaluated += set;
            for (agent, look) in &now {
                let Some(pose) = look.want else {
                    continue;
                };
                frames += 1;
                assert!(pose.fixed && pose.fading.is_none());
                assert!((look.seconds() - arm_seconds(pose.play)).abs() < 1e-3);
                if pose.play.clip == Clip::Walk {
                    let first = poses.entry(*agent).or_insert(look.bones.clone());
                    assert_eq!(&look.bones, first, "zappelt beim Gehen");
                }
                if look.clips == 0 {
                    rests += 1;
                    assert_eq!(look.bones, last[agent].bones, "{agent:?}");
                }
            }
            last = now;
        }
        println!("{scale:?}: {evaluated} von {frames} ausgewertet");
        assert!(poses.len() > 3, "{} Gehende", poses.len());
        assert!(evaluated > 10 && evaluated * 10 < rests, "{evaluated}");
    }
}

/// Der erste Moment der App: Bevy wertet noch keine Clips aus. Die feste Pose kommt trotzdem
/// in die Knochen, sonst zeigte das erste Bild einer Aufnahme alle in Standhaltung.
#[test]
fn feste_pose_ab_dem_ersten_bild() {
    let mut app = town(SimTime::at(1, 6, 25), TimeScale::X20);
    clock(&mut app).paused = true;
    for _ in 0..3 {
        app.update();
    }
    let mut turned = 0;
    for (agent, look) in looks(&mut app) {
        let pose = look.want.unwrap();
        assert!(
            (look.seconds() - pose.play.seconds).abs() < 1e-3,
            "{agent:?}"
        );
        assert_eq!(look.clips, 0);
        turned += usize::from(look.seconds() > 0.1);
    }
    assert!(turned > 3, "{turned}");
}

/// Eine Aufnahme zeigt jeden in derselben Pose, gleich was vorher lief und wohin die Kamera
/// sah, auch wen der Schnitt verbirgt: Er wirft Schatten.
#[test]
fn gleiche_aufnahme_gleiche_knochen() {
    let end = SimTime::at(1, 6, 47);
    let shoot = |app: &mut App| {
        // Wie in `main`: Der Takt einer Serie hat nie einen Tick angefangen.
        *clock(app) = Clockwork::new(TimeScale::X5);
        clock(app).held = true;
        app.world_mut().resource_mut::<Sim>().0.run_until(end, true);
        app.world_mut().resource_mut::<ViewCut>().floor = Some(0);
        for _ in 0..3 {
            app.update();
        }
        let mut out = looks(app);
        out.retain(|_, look| look.want.is_some());
        assert!(out.values().all(|look| look.clips == 0));
        out
    };
    let mut fresh = town(SimTime::at(1, 6, 46), TimeScale::X5);
    let mut used = town(SimTime::at(1, 6, 15), TimeScale::X5);
    for _ in 0..300 {
        used.update();
    }
    look_away(&mut used);
    for _ in 0..30 {
        used.update();
    }
    let first = shoot(&mut fresh);
    assert_eq!(first, shoot(&mut used));
    assert_eq!(first, shoot(&mut fresh), "dieselbe App noch einmal");
    let walks = |l: &&Look| l.want.is_some_and(|p| p.play.clip == Clip::Walk);
    let walkers = first.values().filter(walks).count();
    println!("{} Figuren, {walkers} gehen", first.len());
    assert!(first.len() > 5 && walkers > 0);
}

/// Bei 1× drehen sich die Beine genau so weit, wie der Körper im Bild vorankommt, auch beim
/// Gleiten. Gemessen am Knochen, nicht am Clip.
#[test]
fn schritte_passen_zum_weg() {
    let mut app = town(SimTime::at(1, 6, 25), TimeScale::X1);
    let mut last = looks(&mut app);
    let mut ways: BTreeMap<AgentId, f32> = BTreeMap::new();
    let mut glided = BTreeSet::new();
    for _ in 0..3_000 {
        app.update();
        let now = looks(&mut app);
        let glide = app.world().resource::<Glide>();
        let gliding: BTreeSet<AgentId> = (now.keys().copied())
            .filter(|agent| glide.way(*agent).is_some())
            .collect();
        for (agent, look) in &now {
            assert!(look.paused, "{agent:?}: Bevys Uhr läuft");
            // Nur wer in beiden Bildern allein diesen Clip zeigt.
            let alone = |l: &Look| l.want.filter(|p| p.fading.is_none()).map(|p| p.play.clip);
            let Some(old) = last.get(agent) else {
                continue;
            };
            if [look, old].map(alone) != [Some(Clip::Walk); 2] {
                continue;
            }
            let way = look.at.translation.xz().distance(old.at.translation.xz());
            let turned = (look.seconds() - old.seconds()).rem_euclid(1.0);
            let off = (turned - way / WALK_STRIDE).rem_euclid(1.0);
            // Schneller bewegt niemand die Beine, dann rutscht er. Beim Gleiten ist mehr erlaubt.
            let glides = gliding.contains(agent) || glided.contains(agent);
            let most = if glides { 3.0 } else { 1.75 };
            if way / WALK_STRIDE * 60.0 < most {
                assert!(off.min(1.0 - off) < 2e-3, "{agent:?}: {turned}, {way} m");
                *ways.entry(*agent).or_default() += way;
            }
        }
        (last, glided) = (now, gliding);
    }
    println!("{ways:?}");
    assert!(ways.values().any(|way| *way > 2.0));
}

/// Wen man nicht sehen kann, für den laufen keine Clips: hinter dem Schnitt, außerhalb des
/// Sichtkegels und solange er in der Außenwelt ist. Kommt er zurück, stimmt schon das erste
/// Bild. Wer liegt, hält still: Seine Knochen stimmen auch ohne Clips.
#[test]
fn verborgene_ohne_clips() {
    let mut app = town(SimTime::at(1, 7, 0), TimeScale::X1);
    let (mut cut, mut away, mut gone, mut back) = (0, 0, 0, 0);
    let mut last: BTreeMap<AgentId, Look> = BTreeMap::new();
    for i in 0..1_200 {
        if i % 40 == 0 {
            app.world_mut().resource_mut::<ViewCut>().floor = [None, Some(0)][i / 40 % 2];
        }
        if i == 300 {
            // Schnell genug, dass jemand zur Arbeit fährt.
            app.world_mut()
                .resource_scope(|world, mut clock: Mut<Clockwork>| {
                    clock.set_scale(&mut world.resource_mut::<Sim>().0, TimeScale::X5);
                });
        }
        let looks_away = i / 100 % 2 == 0;
        if looks_away {
            look_away(&mut app);
        } else {
            let floor = app.world().resource::<ViewCut>().floor;
            from_above(&mut app);
            app.world_mut().resource_mut::<ViewCut>().floor = floor;
        }
        app.update();
        let now = looks(&mut app);
        let world = app.world();
        let shown = world.resource::<ViewCut>();
        for (agent, look) in &now {
            let v = scene(world).agents.iter().find(|v| v.agent == *agent);
            let in_cut = v.is_some_and(|v| crate::agents::capsule_shown(shown, v));
            assert_eq!(look.want.is_some(), in_cut);
            if in_cut && !looks_away {
                let pose = look.want.unwrap();
                assert!(look.clips > 0 || pose.fixed, "{agent:?}");
                let plays = [Some(pose.play), pose.fading];
                let seconds = plays.iter().flatten().map(|p| p.weight * arm_seconds(*p));
                let seconds: f32 = seconds.sum();
                assert!((look.seconds() - seconds).abs() < 1e-3, "{agent:?}");
                back += usize::from(last.get(agent).is_some_and(|l| l.clips == 0));
                continue;
            }
            assert_eq!(look.clips, 0, "{agent:?}");
            if let Some(old) = last.get(agent) {
                assert_eq!(look.bones, old.bones, "{agent:?}");
            }
            cut += usize::from(v.is_some() && !in_cut);
            away += usize::from(in_cut);
            gone += usize::from(v.is_none());
        }
        last = now;
    }
    println!(
        "{cut} hinter dem Schnitt, {away} außer Sicht, {gone} in der Außenwelt, {back} zurück"
    );
    assert!(cut > 500 && away > 500 && gone > 100 && back > 20);
}

fn at(v: SimVec3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// Von 6 Uhr an bei 5×: Wer in der Szene sitzt oder liegt, tut es auch als Figur, an seinem
/// Platz und so hoch wie sein Möbel. Steht er auf, steht oder geht sie am Boden, nie noch
/// halb im Liegen.
#[test]
fn ruhende_an_ihrem_platz() {
    let mut app = town_of(SimTime::at(1, 6, 0), TimeScale::X5, solid_set, mini_set());
    from_above(&mut app);
    let (mut sitting, mut lying, mut risen) = (0, 0, 0);
    let mut resting = BTreeSet::new();
    for _ in 0..3_000 {
        app.update();
        let now = looks(&mut app);
        let world = app.world();
        let (glide, moves) = (world.resource::<Glide>(), world.resource::<Moves>());
        for (v, raw) in scene(world).agents.iter().zip(&raw(world).agents) {
            assert_eq!(v.agent, raw.agent);
            let look = &now[&v.agent];
            let pose = look.want.unwrap();
            assert!(pose.fading.is_none(), "{}: überblendet", v.label);
            let rests = matches!(pose.play.clip, Clip::Lie | Clip::Sit);
            if rests {
                let spot = moves.tracks[&v.agent].seen.spot.unwrap();
                let (stance, height) = match pose.play.clip {
                    Clip::Sit => (Stance::Sit, 0.0),
                    _ => (Stance::Lie, 0.58),
                };
                assert_eq!(spot.stance(), stance, "{}", v.label);
                let foot = spot.foot(LEG) + Vec3::Y * height;
                let off = look.at.translation.distance(foot);
                assert!(off < 1e-4, "{}: {off} m daneben", v.label);
                match stance {
                    Stance::Sit => sitting += 1,
                    _ => lying += 1,
                }
                resting.insert(v.agent);
            } else if resting.remove(&v.agent) {
                assert_eq!(look.at.translation.y, v.position.y, "{}", v.label);
                risen += 1;
            }
            // Vor dem Fernseher steht man, wie auch immer die Szene es nennt.
            let watches = raw.action.as_ref().is_some_and(|a| a.tag == "sit_watch");
            if raw.posture != Posture::Standing && !watches && glide.way(v.agent).is_none() {
                assert!(rests, "{}: {:?}", v.label, pose.play.clip);
            }
        }
    }
    println!("{sitting} mal im Sitzen, {lying} im Liegen, {risen} mal aufgestanden");
    assert!(sitting > 200 && lying > 5_000 && risen > 5);
}

/// Der erste in der Szene ohne Gleiten, der `tag` tut.
fn doing(app: &App, tag: &str) -> Option<AgentVisual> {
    let tag = |v: &AgentVisual| v.action.as_ref().is_some_and(|a| a.tag == tag);
    raw(app.world()).agents.into_iter().find(tag)
}

/// Rechnet `app` ab ihrer Zeit weiter, bis jemand `tag` tut, ohne Bilder dazwischen.
fn until(app: &mut App, tag: &str) -> AgentVisual {
    loop {
        if let Some(v) = doing(app, tag) {
            return v;
        }
        let sim = &mut app.world_mut().resource_mut::<Sim>().0;
        let next = sim.now() + SimTime::TICKS_PER_MINUTE;
        assert!(next < SimTime::at(3, 0, 0), "niemand mit {tag}");
        sim.run_until(next, true);
    }
}

/// Alle Plätze in einer Aufnahme: Haltung, Fußpunkt vor dem Slot und Höhe, mit Modell und als
/// Kasten. Schild und Fadenkreuz folgen dem Körper. Ohne freie Spalte in der Lichttextur
/// bleibt dort die Kapsel, wo und wie die Szene sie zeigt.
#[test]
fn jeder_platz_im_bild() {
    let run = |tag: &str, boxed: bool, columns: Option<usize>| {
        let models = if boxed {
            |_: &_| ModelSet::default()
        } else {
            solid_set
        };
        let mut app = town_of(SimTime::at(1, 3, 0), TimeScale::X5, models, resting_set());
        from_above(&mut app);
        clock(&mut app).held = true;
        if let Some(columns) = columns {
            let world = app.world_mut();
            let mut light = FigureLight::new(&mut world.resource_mut::<Assets<Image>>(), columns);
            light.claim();
            world.insert_resource(light);
            world.insert_resource(Figures::default());
        }
        let mut raw = until(&mut app, tag);
        if let Some(action) = raw.action.filter(|_| tag.contains("sit")) {
            // In der Mitte sitzt er, davor und danach setzt er sich oder steht auf.
            let middle = action.started_at + (action.ends_at - action.started_at) / 2;
            app.world_mut()
                .resource_mut::<Sim>()
                .0
                .run_until(middle, true);
        }
        raw = doing(&app, tag).unwrap();
        app.update();
        app.update();
        let agents = scene(app.world()).agents.iter();
        let v = agents.clone().find(|v| v.agent == raw.agent).unwrap();
        let v = v.clone();
        let body = app.world().resource::<Figures>().body(&v);
        let has_figure = app.world().resource::<Figures>().has(v.agent);
        let figure = looks(&mut app).remove(&v.agent).filter(|_| has_figure);
        (raw, v, figure, body)
    };
    // Umrisse der Mini-Figur gegenüber dem Ursprung, der Blick geht nach −Z.
    let upright = Body::upright();
    let sits = (Vec3::new(0.5, 0.0, 0.0), Vec3::new(0.0, 1.5, 1.0));
    let sits = Body {
        axis: sits,
        top: sits.1,
    };
    let lies = Body {
        axis: (Vec3::new(0.5, 0.0, 0.0), Vec3::Z * 2.5),
        top: Vec3::new(0.25, 0.0, 1.25),
    };
    // Weg vom Slot nach vorn: Fußpunkt vor der Mitte des Möbels weniger Slot.
    let foot = 0.25 * LEG;
    for (tag, clip, ahead, height, outline) in [
        ("shower_stand", Clip::Idle, 0.0, [0.07, 0.0], upright),
        (
            "sit_watch",
            Clip::Act(ActClip::FoldArms),
            0.0,
            [0.0, 0.0],
            upright,
        ),
        ("sit_relax", Clip::Sit, 0.2 + foot - 0.3, [0.0, 0.0], sits),
        ("toilet_sit", Clip::Sit, 0.13 + foot - 0.5, [0.0, 0.0], sits),
        ("sleep_lie", Clip::Lie, 0.15, [0.58, 0.92], lies),
    ] {
        for (boxed, height) in [false, true].into_iter().zip(height) {
            let (raw, v, figure, body) = run(tag, boxed, None);
            let figure = figure.unwrap();
            let pose = figure.want.unwrap();
            assert_eq!((pose.play.clip, pose.play.weight), (clip, 1.0), "{tag}");
            let ahead = Quat::from_rotation_y(raw.yaw.to_radians()) * Vec3::NEG_Z * ahead;
            let want = at(raw.position) + ahead + Vec3::Y * height;
            let found = figure.at.translation;
            assert!(found.distance(want) < 2e-3, "{tag}: {found} statt {want}");
            assert_eq!(v.yaw, raw.yaw, "{tag}");
            let want = outline.at(&figure.at);
            for (found, want) in [
                (body.axis.0, want.axis.0),
                (body.axis.1, want.axis.1),
                (body.top, want.top),
            ] {
                assert!(found.distance(want) < 1e-4, "{tag}: {found} statt {want}");
            }
        }
        let (raw, v, figure, body) = run(tag, false, Some(1));
        assert_eq!(v, raw);
        assert!(figure.is_none());
        assert_eq!(body, Body::capsule(&v));
    }
}

/// Wer sitzt, bleibt bei jedem Wechsel des Tempos und in der Pause genau dort sitzen: kein
/// Gleiten, keine andere Haltung, und die Uhr des Clips springt nicht. Ab 20× ruht er.
#[test]
fn tempowechsel_im_sitzen() {
    let start = {
        let mut app = town(SimTime::at(1, 9, 0), TimeScale::X1);
        until(&mut app, "sit_relax");
        app.world().resource::<Sim>().0.now()
    };
    let mut app = town(start, TimeScale::X1);
    let sitter = doing(&app, "sit_relax").unwrap().agent;
    // Hinsetzen dauert 60 Bilder.
    for _ in 0..90 {
        app.update();
    }
    let mut last = looks(&mut app).remove(&sitter).unwrap();
    let place = last.at;
    let mut frames = 0;
    let paces = [
        TimeScale::X1,
        TimeScale::X5,
        TimeScale::X20,
        TimeScale::X5,
        TimeScale::X20,
        TimeScale::X1,
        TimeScale::X20,
        TimeScale::X1,
    ];
    for (i, scale) in paces.into_iter().enumerate() {
        for paused in [false, true] {
            app.world_mut()
                .resource_scope(|world, mut clock: Mut<Clockwork>| {
                    clock.set_scale(&mut world.resource_mut::<Sim>().0, scale);
                    clock.paused = paused;
                });
            for frame in 0..6 {
                app.update();
                if doing(&app, "sit_relax").is_none_or(|v| v.agent != sitter) {
                    panic!("steht nach {i} Wechseln schon auf");
                }
                assert!(app.world().resource::<Glide>().way(sitter).is_none());
                let now = looks(&mut app).remove(&sitter).unwrap();
                let pose = now.want.unwrap();
                assert_eq!(now.at, place, "{scale:?}");
                assert_eq!((pose.play.clip, pose.play.weight), (Clip::Sit, 1.0));
                assert!(pose.fading.is_none());
                let still = paused || scale == TimeScale::X20;
                // Ein Bild dauert 1/60 s, der Clip der Mini-Figur 1 s.
                let step = (now.seconds() - last.seconds()).rem_euclid(1.0);
                let want = if still { 0.0 } else { 1.0 / 60.0 };
                let off = (step - want).rem_euclid(1.0);
                assert!(off.min(1.0 - off) < 1e-3, "{scale:?} {paused}: {step} s");
                assert!(!still || frame == 0 || now.clips == 0, "{scale:?}");
                last = now;
                frames += 1;
            }
        }
    }
    assert_eq!(frames, 8 * 2 * 6);
}

/// Mitten im Sitzen, Liegen und Duschen gespeichert und geladen: Schon das erste Bild zeigt
/// jeden an seinem Platz in seiner Haltung, ohne Überblenden und ohne Gleiten.
#[test]
fn geladen_mitten_im_sitzen() {
    for (tag, from, clip) in [
        ("sit_relax", SimTime::at(1, 9, 0), Clip::Sit),
        ("toilet_sit", SimTime::at(1, 3, 0), Clip::Sit),
        ("sleep_lie", SimTime::at(1, 2, 0), Clip::Lie),
        ("shower_stand", SimTime::at(1, 3, 0), Clip::Idle),
    ] {
        for scale in [TimeScale::X1, TimeScale::X20] {
            let mut played = town_of(from, scale, solid_set, mini_set());
            from_above(&mut played);
            let who = until(&mut played, tag).agent;
            // So lange, dass niemand mehr überblendet, auch wer eben noch lag.
            for _ in 0..30 {
                played.update();
            }
            assert_eq!(doing(&played, tag).map(|v| v.agent), Some(who), "{tag}");
            let before = looks(&mut played).remove(&who).unwrap();
            let state = played.world().resource::<Sim>().0.snapshot();

            let load = |registry: &Registry, _| restored(registry, state);
            let mut app = town_swapped(SimTime::at(1, 0, 0), scale, solid_set, mini_set(), load);
            app.update();
            let world = app.world_mut();
            let mut roots = world.query::<(&FigureRoot, &Transform, &Puppet)>();
            let first = roots.iter(world).find(|(root, ..)| root.agent == who);
            let (_, at, puppet) = first.unwrap();
            let pose = puppet.want.unwrap();
            assert_eq!((pose.play.clip, pose.play.weight), (clip, 1.0), "{tag}");
            assert!(pose.fading.is_none(), "{tag}");
            let off = at.translation.distance(before.at.translation);
            assert!(
                off < 1e-4 && at.rotation == before.at.rotation,
                "{tag}: {off}"
            );
        }
    }
}

/// Liegt jemand am unteren Rand des Bilds, wertet Bevy seine Pose trotzdem aus, solange der
/// Kopf noch hineinragen kann.
#[test]
fn liegende_am_bildrand() {
    let mut app = town_of(
        SimTime::at(1, 2, 0),
        TimeScale::X1,
        solid_set,
        resting_set(),
    );
    look_away(&mut app);
    app.update();
    app.update();
    let lies = |l: &&Look| l.want.is_some_and(|p| p.play.clip == Clip::Lie);
    let lying = looks(&mut app);
    let beds: Vec<Transform> = lying.values().filter(lies).map(|l| l.at).collect();
    assert!(beds.len() > 10, "{}", beds.len());
    for bed in beds {
        look_away(&mut app);
        app.update();
        // Senkrecht von oben. Der Ursprung liegt außerhalb des Bilds, der Körper reicht 1 m
        // hinein.
        let world = app.world_mut();
        let mut lens = world.query_filtered::<&Projection, With<FlyCam>>();
        let Projection::Perspective(lens) = lens.single(world).unwrap() else {
            panic!("ohne Perspektive");
        };
        let up = 6.0;
        let half = up * (lens.fov / 2.0).tan();
        let back = bed.back().as_vec3();
        let eye = bed.translation + back * (half + 0.3) + Vec3::Y * up;
        let point = CamPoint::looking(eye, eye - Vec3::Y + bed.forward() * 1e-3);
        aim(&mut app, point);
        app.update();
        let now = looks(&mut app);
        let look = now.values().find(|l| l.at == bed).unwrap();
        // Entweder jetzt ausgewertet oder schon vorher.
        let turned = look.bones[0].rotation.z;
        assert!(
            (turned - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3,
            "{turned}"
        );
    }
}

/// Nach dem Fernsehen ist jeder einen Tick lang ohne Aufgabe. Im Spiel bleibt er so lange
/// stehen, wo er war. Eine Aufnahme zeigt ihn, wo die Szene ihn zeigt, auch wenn das Bild
/// davor ihn beim Fernsehen hatte.
#[test]
fn aufnahme_erinnert_sich_an_keinen_platz() {
    let mut app = town_of(SimTime::at(1, 9, 0), TimeScale::X5, solid_set, mini_set());
    clock(&mut app).held = true;
    let mut watching = BTreeSet::new();
    let mut gaps = 0;
    while gaps < 3 {
        let sim = &mut app.world_mut().resource_mut::<Sim>().0;
        let next = sim.now() + 1;
        assert!(next < SimTime::at(1, 14, 0), "nur {gaps} Lücken");
        sim.run_until(next, true);
        app.update();
        let world = app.world();
        for (v, raw) in scene(world).agents.iter().zip(&raw(world).agents) {
            if raw.action.as_ref().is_some_and(|a| a.tag == "sit_watch") {
                watching.insert(v.agent);
            } else if watching.remove(&v.agent) {
                assert_eq!((v.position, v.posture), (raw.position, raw.posture));
                gaps += usize::from(raw.action.is_none());
            }
        }
    }
}

/// `mini` bei 5×, kurz bevor nach `from` jemand mit `tag` anfängt.
fn just_before(tag: &str, from: SimTime) -> App {
    let doing = |app: &App| -> BTreeSet<AgentId> {
        let agents = raw(app.world()).agents.into_iter();
        let busy = agents.filter(|v| v.action.as_ref().is_some_and(|a| a.tag == tag));
        busy.map(|v| v.agent).collect()
    };
    let mut app = town_of(from, TimeScale::X5, solid_set, mini_set());
    let (mut at, mut before) = (from, doing(&app));
    loop {
        at = at + SimTime::TICKS_PER_MINUTE;
        assert!(at < SimTime::at(3, 0, 0), "niemand mit {tag}");
        app.world_mut().resource_mut::<Sim>().0.run_until(at, true);
        let now = doing(&app);
        if !now.is_subset(&before) {
            break;
        }
        before = now;
    }
    let start = SimTime::from_ticks(at.ticks() - 2 * SimTime::TICKS_PER_MINUTE);
    let mut app = town_of(start, TimeScale::X5, solid_set, mini_set());
    from_above(&mut app);
    app
}

/// Der Platz gilt schon, während der Bewohner noch dorthin gleitet: Das Gleiten führt ihn
/// zum Platz. Stünde der Platz erst danach fest, spränge er am Ende dorthin.
#[test]
fn platz_gilt_schon_im_gleiten() {
    for (tag, from) in [
        ("shower_stand", SimTime::at(1, 3, 0)),
        ("toilet_sit", SimTime::at(1, 3, 0)),
        ("sit_watch", SimTime::at(1, 9, 0)),
        ("sit_relax", SimTime::at(1, 8, 30)),
        ("sleep_lie", SimTime::at(1, 18, 0)),
    ] {
        let mut app = just_before(tag, from);
        let (mut gliding, mut there) = (0, 0);
        let mut last: BTreeMap<AgentId, f32> = BTreeMap::new();
        for _ in 0..400 {
            app.update();
            let world = app.world();
            let (glide, moves) = (world.resource::<Glide>(), world.resource::<Moves>());
            for (v, raw) in scene(world).agents.iter().zip(&raw(world).agents) {
                let at_slot = raw.action.as_ref().is_some_and(|a| a.tag == tag);
                let Some(track) = moves.tracks.get(&v.agent).filter(|_| at_slot) else {
                    last.remove(&v.agent);
                    continue;
                };
                let foot = track.seen.spot.map(|spot| spot.foot(LEG));
                let foot = foot.unwrap_or_else(|| panic!("{tag}: ohne Platz"));
                let shown = Vec3::new(v.position.x, v.position.y, v.position.z);
                let rest = shown.xz().distance(foot.xz());
                if glide.way(v.agent).is_some() {
                    let before = last.insert(v.agent, rest).unwrap_or(f32::MAX);
                    assert!(rest <= before, "{tag}: {rest} m nach {before} m");
                    gliding += 1;
                } else {
                    assert!(rest < 1e-3, "{tag}: {rest} m daneben");
                    there += 1;
                }
            }
        }
        println!("{tag}: {gliding} mal gleitend, {there} mal am Platz");
        assert!(gliding > 5 && there > 50, "{tag}: {gliding}, {there}");
    }
}

/// Wer duscht, steigt auf den Boden der Wanne und danach wieder herunter. Schild und
/// Fadenkreuz erfahren in jedem Bild dieselbe Höhe.
#[test]
fn hoehe_folgt_in_die_dusche_und_heraus() {
    let mut app = just_before("shower_stand", SimTime::at(1, 3, 0));
    // Höhen in der Reihenfolge, in der sie vorkommen.
    let mut heights: BTreeMap<AgentId, Vec<f32>> = BTreeMap::new();
    for _ in 0..1_500 {
        app.update();
        let now = looks(&mut app);
        let world = app.world();
        let figures = world.resource::<Figures>();
        for v in &scene(world).agents {
            if !figures.shows(v.agent) {
                continue;
            }
            let look = &now[&v.agent];
            let lift = look.want.unwrap().lift;
            let real = look.at.translation.y - v.position.y;
            assert!((lift - real).abs() < 1e-5, "{}: {lift}, {real}", v.label);
            // Der Umriss beginnt bei jeder Haltung an den Füßen.
            if look.want.unwrap().play.clip == Clip::Idle {
                let feet = figures.body(v).axis.0.y - CAPSULE_RADIUS;
                assert!((feet - look.at.translation.y).abs() < 1e-4, "{}", v.label);
            }
            let seen = heights.entry(v.agent).or_default();
            if seen.last() != Some(&lift) {
                seen.push(lift);
            }
        }
    }
    println!("{heights:?}");
    let whole = |h: &&Vec<f32>| h.windows(3).any(|h| h == [0.0, 0.07, 0.0]);
    assert!(heights.values().filter(whole).count() > 0, "{heights:?}");
}

/// Auch das Setzen der Clips zählt zur Zeit der Posen.
#[test]
fn setzen_der_clips_zaehlt_zur_posenzeit() {
    #[derive(Resource, Default)]
    struct Before(std::time::Duration);
    #[derive(Resource, Default)]
    struct After(std::time::Duration);
    let mut app = town(SimTime::at(1, 6, 25), TimeScale::X1);
    app.init_resource::<Before>()
        .init_resource::<After>()
        .add_systems(
            PostUpdate,
            (
                (|spent: Res<PoseSpent>, mut out: ResMut<Before>| out.0 = spent.own).before(play),
                (|spent: Res<PoseSpent>, mut out: ResMut<After>| out.0 = spent.own).after(play),
            ),
        );
    for _ in 0..5 {
        app.update();
    }
    assert!(animated(&app) > 0);
    let (before, after) = (
        app.world().resource::<Before>().0,
        app.world().resource::<After>().0,
    );
    assert!(!before.is_zero() && after > before, "{before:?}, {after:?}");
}

/// Knapp neben dem Bild läuft eine Figur weiter: Arm oder Bein können noch darin sein.
/// Weiter draußen nicht mehr.
#[test]
fn am_bildrand_laufen_die_clips_weiter() {
    /// Abstand der Kamera in Blickrichtung (Meter).
    const AWAY: f32 = 10.0;
    let mut app = town(SimTime::at(1, 6, 25), TimeScale::X1);
    app.update();
    app.update();
    let agents: Vec<_> = looks(&mut app).into_keys().collect();
    let mut seen = 0;
    for agent in agents {
        // So weit liegt die Mitte der Figur unter dem unteren Rand des Bilds.
        for (outside, runs) in [(0.5, true), (1.5, true), (3.0, false)] {
            let Some(look) = looks(&mut app).remove(&agent) else {
                continue;
            };
            let world = app.world_mut();
            let mut lens = world.query_filtered::<&Projection, With<FlyCam>>();
            let Projection::Perspective(lens) = lens.single(world).unwrap() else {
                panic!("ohne Perspektive");
            };
            let half = lens.fov / 2.0;
            let up = (outside + AWAY * half.sin()) / half.cos();
            let middle = look.at.translation + Vec3::Y * 0.9;
            let eye = middle + Vec3::new(0.0, up, AWAY);
            aim(&mut app, CamPoint::looking(eye, eye - Vec3::Z));
            app.update();
            let now = &looks(&mut app)[&agent];
            // Wer liegt, hält still.
            if now.want.is_some_and(|p| !p.fixed) {
                assert_eq!(now.clips > 0, runs, "{agent:?}: {outside} m daneben");
                seen += 1;
            }
        }
    }
    assert!(seen > 15, "{seen}");
}

/// Was in `mini` von selbst vorkommt, in einer Aufnahme 0,4 s nach dem Beginn. Der Arm steht
/// dort, wo ihn der Clip der Mini-Figur zu dieser Zeit hat.
#[test]
fn taetigkeiten_im_bild() {
    use ActClip::{Consume, FoldArms, Interact, PickUp};
    for (tag, want) in [
        ("sit_watch", FoldArms),
        ("eat_stand", Consume),
        ("drink_stand", Consume),
        // Aus der Hand, ohne Möbel.
        ("drink", Consume),
        ("counter_serve", Interact),
        ("counter_buy", Interact),
        ("cook_stand", Interact),
        ("oven_bake", Interact),
        ("wash_stand", Interact),
        ("pick_up", PickUp),
        ("put_down", PickUp),
    ] {
        let mut app = town_of(SimTime::at(1, 0, 0), TimeScale::X1, solid_set, mini_set());
        from_above(&mut app);
        clock(&mut app).held = true;
        // Von einem losen Gegenstand ist nichts zu sehen, außer beim Trinken.
        let fits = |v: &AgentVisual| {
            let action = v.action.as_ref();
            action.is_some_and(|a| a.tag == tag && (a.object_type.is_some() || tag == "drink"))
        };
        let who = loop {
            let found = raw(app.world()).agents.into_iter().find(fits);
            let sim = &mut app.world_mut().resource_mut::<Sim>().0;
            // Die Szene liegt einen Tick zurück.
            if let Some(v) = found {
                let action = v.action.unwrap();
                let at = action.started_at + 13;
                if sim.now() <= at && at < action.ends_at {
                    sim.run_until(at, true);
                    break v.agent;
                }
            }
            let next = sim.now() + 10;
            assert!(next < SimTime::at(4, 0, 0), "niemand mit {tag}");
            sim.run_until(next, true);
        };
        app.update();
        app.update();
        let look = looks(&mut app).remove(&who).unwrap();
        let pose = look.want.unwrap();
        let Clip::Act(clip) = pose.play.clip else {
            panic!("{tag}: {pose:?}");
        };
        assert_eq!(clip, want, "{tag}");
        assert_eq!((pose.play.weight, pose.fading), (1.0, None));
        assert!((look.seconds() - pose.play.seconds).abs() < 1e-3, "{tag}");
        if clip != FoldArms {
            // Kurze Gesten laufen bis doppelt so schnell.
            assert!((0.39..0.81).contains(&pose.play.seconds), "{tag}: {pose:?}");
        }
    }
}

/// Mitten im Bild wechselt am Arm nur dann etwas sprunghaft, wenn das Tempo es will: Bei 1×
/// blendet jede Tätigkeit ein und aus, und der ausblendende Clip bleibt stehen. Jede Geste
/// beginnt erst, wenn der Bewohner steht, auch wenn die Tätigkeit im Gleiten schon lief.
#[test]
fn taetigkeiten_blenden_bei_1x() {
    let mut app = town(SimTime::at(1, 6, 30), TimeScale::X1);
    let (mut last, mut out, mut into, mut late) = (looks(&mut app), 0, 0, 0);
    let mut still = BTreeMap::new();
    for _ in 0..3_600 {
        app.update();
        let glide = app.world().resource::<Glide>();
        for v in &scene(app.world()).agents {
            let still = still.entry(v.agent).or_insert(0_u32);
            let rests = v.walked.is_none() && glide.way(v.agent).is_none();
            *still = if rests { *still + 1 } else { 0 };
        }
        let now = looks(&mut app);
        for (agent, look) in &now {
            let (Some(pose), Some(old)) = (look.want, last.get(agent).and_then(|l| l.want)) else {
                continue;
            };
            let weight = |pose: &Pose, clip| {
                let plays = [Some(pose.play), pose.fading];
                let mut of = plays.into_iter().flatten().filter(|p| p.clip == clip);
                of.next().map_or(0.0, |p| p.weight)
            };
            for clip in ActClip::ALL.map(Clip::Act) {
                let step = (weight(&pose, clip) - weight(&old, clip)).abs();
                assert!(step < 1.0 / 60.0 / pose::BLEND_SECONDS + 1e-4, "{clip:?}");
            }
            if let Clip::Act(act) = pose.play.clip
                && !act.loops()
                && !matches!(old.play.clip, Clip::Act(_))
            {
                // Blendet noch der Schritt aus, ist sie im ersten Bild schon weiter. Schneller
                // als doppelt läuft keine.
                let most = 2.0 * still[agent] as f32 / 60.0 + 1e-3;
                let seconds = pose.play.seconds;
                assert!(
                    seconds <= most,
                    "{act:?} beginnt bei {seconds} s statt {most} s"
                );
                let moved = old.play.clip == Clip::Walk;
                late += u32::from(moved);
            }
            if let (Clip::Act(_), Some(fades)) = (pose.play.clip, pose.fading) {
                into += u32::from(!matches!(fades.clip, Clip::Act(_)));
            }
            if let (Some(a), Some(b)) = (old.fading, pose.fading)
                && a.clip == b.clip
                && matches!(a.clip, Clip::Act(_))
            {
                assert_eq!(a.seconds, b.seconds);
                out += 1;
            }
        }
        last = now;
    }
    println!("{into} Bilder beim Einblenden, {out} beim Ausblenden, {late} nach einem Weg");
    assert!(into > 50 && out > 50 && late > 5);
}

/// Endet eine Aufgabe und die nächste beginnt am selben Platz, geht die Anzeige glatt
/// weiter. Dazwischen kennt die Szene bis zu zwei Ticks lang keine Tätigkeit, und an der Theke
/// unterbricht jeder Kunde den Verkäufer, auch mitten in der Geste. Kein Clip springt in der
/// Zeit, solange man ihn sieht, keiner blitzt nur kurz auf, und keine Geste bricht ab.
#[test]
fn wechsel_ohne_zucken() {
    for (scale, starts, frames) in [
        (TimeScale::X1, [230_400, 230_850, 231_300], 900),
        (TimeScale::X5, [219_600, 226_000, 232_600], 1_800),
    ] {
        let (mut gaps, mut direct, mut cut) = (0, 0, 0);
        for start in starts {
            let mut app = town(SimTime(start), scale);
            let mut last = looks(&mut app);
            // Letztes Bild einer Tätigkeit: ihr Beginn, wo sie war, die Pose, und wie viele
            // Bilder es her ist.
            let mut done: BTreeMap<AgentId, (SimTime, Vec3, Pose, u32)> = BTreeMap::new();
            // Der gezeigte Clip, seit wie vielen Bildern, und der davor.
            let mut runs: BTreeMap<AgentId, (Clip, u32, Option<Clip>)> = BTreeMap::new();
            for _ in 0..frames {
                app.update();
                let t = app.world().resource::<Sim>().0.now().ticks();
                let now = looks(&mut app);
                for v in &raw(app.world()).agents {
                    let pose = |of: &BTreeMap<AgentId, Look>| of.get(&v.agent)?.want;
                    let (Some(pose), Some(old)) = (pose(&now), pose(&last)) else {
                        done.remove(&v.agent);
                        runs.remove(&v.agent);
                        continue;
                    };
                    let what = format!("{scale:?} {t} {}", v.label);
                    let foot = now[&v.agent].at.translation;
                    if let Some(action) = &v.action {
                        let entry = (action.started_at, foot, pose, 0);
                        let before = done.insert(v.agent, entry);
                        if let Some((started_at, at, before, gap)) = before
                            && started_at != action.started_at
                            && at == foot
                        {
                            gaps += u32::from(gap > 0);
                            direct += u32::from(gap == 0);
                            // Höchstens doppelt so schnell, dann läuft sie jetzt noch.
                            let ends = before.play.seconds + 2.0 * (gap + 1) as f32 / 60.0;
                            let gesture = matches!(before.play.clip, Clip::Act(c) if !c.loops());
                            if gesture && ends < 1.0 {
                                let goes_on = pose.play.clip == before.play.clip
                                    && pose.play.seconds > before.play.seconds;
                                assert!(goes_on, "{what}: {before:?} bricht ab, {pose:?}");
                                cut += 1;
                            }
                        }
                    } else if let Some((.., gap)) = done.get_mut(&v.agent) {
                        *gap += 1;
                        if *gap > 4 || v.walked.is_some() {
                            done.remove(&v.agent);
                        }
                    }
                    for clip in ActClip::ALL.map(Clip::Act) {
                        let of = |pose: &Pose| {
                            let plays = [Some(pose.play), pose.fading];
                            plays.into_iter().flatten().find(|p| p.clip == clip)
                        };
                        let (Some(a), Some(b)) = (of(&old), of(&pose)) else {
                            continue;
                        };
                        // Eine Geste endet, wie sie beginnt. Dort und in Schleifen darf es
                        // von vorn losgehen.
                        let step = (b.seconds - a.seconds).rem_euclid(1.0);
                        let seen = a.weight.min(b.weight) > 0.02;
                        let jumps = seen && (0.035..0.999).contains(&step);
                        assert!(!jumps, "{what}: Sprung von {a:?} zu {b:?}");
                    }
                    let run = runs.entry(v.agent).or_insert((pose.play.clip, 0, None));
                    if run.0 != pose.play.clip {
                        let acts = |clip| matches!(clip, Clip::Act(_));
                        let flash = run.1 <= 2 && run.2.is_some_and(acts) && acts(pose.play.clip);
                        assert!(!flash, "{what}: {run:?}, dann {:?}", pose.play);
                        *run = (pose.play.clip, 0, Some(run.0));
                    }
                    run.1 += 1;
                }
                last = now;
            }
        }
        println!("{scale:?}: {gaps} mit Lücke, {direct} ohne, {cut} mitten in der Geste");
        assert!(gaps > 4 && cut > 0);
        assert!(scale == TimeScale::X1 || direct > 4);
    }
}

/// Einen Tag kennt die Ansicht nicht: Sie meldet ihn, einmal für alle.
#[test]
fn unbekannter_tag_aus_der_szene() {
    let mut app = town(SimTime::at(1, 9, 0), TimeScale::X1);
    let mut v = until(&mut app, "sit_relax");
    app.update();
    v.action.as_mut().unwrap().tag = "tanzen".into();
    let world = app.world_mut();
    let now = now(world.resource(), world.resource(), world.resource());
    let (mut moves, looks) = (
        world.remove_resource::<Moves>().unwrap(),
        world.remove_resource::<Looks>().unwrap(),
    );
    assert!(moves.unknown.clone().note("tanzen").is_some());
    let motion = &looks.of(&v).unwrap().1.motion;
    let pose = moves.advance(&v, &now, &Glide::default(), motion);
    assert!(pose.is_some());
    assert_eq!(moves.unknown.note("tanzen"), None);
}

/// Bett in `mini`, das kaputtgeht, und wann wer es repariert.
const BED: &str = "a_flat_1_bed_1";

pub(crate) fn break_bed(sim: &mut SimWorld) {
    assert!(sim.fail_object_for_test(city_sim::object_id("mini", BED)));
}

pub(crate) fn repairer(from: SimTime) -> (AgentId, SimTime, SimTime) {
    let args = crate::args::parse(std::iter::empty()).unwrap();
    let (content, mut sim, _) = crate::load(&args, from).unwrap();
    break_bed(&mut sim);
    loop {
        assert!(sim.now() < from + 5 * SimTime::TICKS_PER_DAY, "niemand");
        sim.run_until(sim.now() + 600, true);
        let scene = CurrentScene::at(&sim, &content, 0.0).0;
        for v in scene.agents {
            let action = v.action.filter(|a| a.tag == "repair");
            if let Some(a) = action.filter(|a| a.object_type.as_deref() == Some("bed")) {
                return (v.agent, a.started_at, a.ends_at);
            }
        }
    }
}

/// Wer das Bett repariert, kniet am Fußende. In LOD 0 geht sein Körper vorher und nachher
/// durch das Bett bis zum Slot; die Figur bleibt so lange am Fußende, ohne Sprung und ohne
/// Gleiten. In LOD 2 gleitet sie dorthin. Schild und Fadenkreuz folgen ihr. Mit älteren
/// Clips dasselbe im Stehen.
#[test]
fn handwerker_am_bett() {
    let from = SimTime::at(0, 6, 0);
    let (worker, starts, ends) = repairer(from);
    for (scale, set, clip) in [
        (TimeScale::X1, mini_set(), Clip::Act(ActClip::Kneel)),
        (TimeScale::X1, older_set(), Clip::Idle),
        (TimeScale::X5, mini_set(), Clip::Act(ActClip::Kneel)),
    ] {
        let full = scale == TimeScale::X1;
        let mut foot = None;
        let mut app = town_swapped(from, scale, solid_set, set, |registry, mut sim| {
            let furnishing = furnish_registry(registry, "mini").unwrap().1;
            let mut beds = furnishing.placements.iter();
            let bed = beds.find(|p| p.object == BED).unwrap();
            let slot = bed.slots[0]
                .point_mm
                .map(city_graybox::coords::mm_to_meters);
            foot = acts::beside(bed, &bed.slots[0]).map(|(at, _)| (at, Vec3::from(slot)));
            break_bed(&mut sim);
            while sim.now() + 60 < starts {
                sim.run_until((sim.now() + 20).min(SimTime(starts.ticks() - 60)), true);
                if full {
                    // Unterwegs geht es nicht immer.
                    let _ = sim.set_full_for_test(worker);
                }
            }
            sim
        });
        let (foot, slot) = foot.unwrap();
        from_above(&mut app);
        app.update();
        let (mut last, mut inside, mut busy, mut glides) = (None, [0, 0], 0, 0);
        // Ein halber Tick je Bild bei 1×; bei 5× sind es fünfmal so viele.
        let most = if full { 0.09 } else { 0.45 };
        let mut skipped = false;
        loop {
            app.update();
            let (t, body) = {
                let sim = &app.world().resource::<Sim>().0;
                (sim.now(), sim.body(worker).is_some())
            };
            assert_eq!(body, full);
            if t > starts + 60 && !skipped {
                // Die Mitte der Arbeit ist immer dieselbe.
                let sim = &mut app.world_mut().resource_mut::<Sim>().0;
                sim.run_until(SimTime(ends.ticks() - 30), true);
                skipped = true;
                continue;
            }
            if t > ends + 60 {
                break;
            }
            let of = |scene: &Scene| {
                let v = scene.agents.iter().find(|v| v.agent == worker);
                v.unwrap().clone()
            };
            let (raw, v) = (of(&raw(app.world())), of(scene(app.world())));
            let gliding = app.world().resource::<Glide>().way(worker).is_some();
            let look = looks(&mut app).remove(&worker).unwrap();
            let pose = look.want.unwrap();
            let shown = look.at.translation;
            // Nie näher am Kopfende als das Fußende. Im Gleiten kommt er von der Seite.
            let deep = |p: Vec3| (p - foot).dot((slot - foot).normalize());
            let on_bed = raw.slot_step.is_some() || raw.action.is_some();
            if on_bed && !gliding {
                assert!(shown.distance(foot) < 2e-3, "{t:?}: {shown} statt {foot}");
                assert!(!matches!(pose.play.clip, Clip::Lie), "{t:?}");
                assert_eq!(v.posture, Posture::Standing);
                assert_eq!(v.walked, None);
                let look = Quat::from_rotation_y(v.yaw.to_radians()) * Vec3::NEG_Z;
                assert!(look.dot((slot - foot).normalize()) > 0.999);
            }
            if on_bed && deep(at(raw.position)) > 0.1 {
                inside[usize::from(t > ends)] += u32::from(raw.walked.is_some());
            }
            if let Some(last) = last {
                let step = shown.distance(last);
                assert!(gliding || step < most, "{t:?}: Sprung um {step} m");
            }
            glides += u32::from(gliding);
            last = Some(shown);
            // Überblenden dauert 0,2 s, das sind sechs Ticks.
            let since = t.ticks().saturating_sub(starts.ticks());
            if raw.action.is_some() && (!full || since > 8) && !gliding {
                busy += 1;
                assert_eq!((pose.play.clip, pose.fading), (clip, None), "{t:?}");
                let body = app.world().resource::<Figures>().body(&v);
                let outline = match clip {
                    Clip::Idle => Body::upright(),
                    _ => Body {
                        axis: (Vec3::new(0.5, 0.0, 0.0), Vec3::new(0.0, 1.5, 1.0)),
                        top: Vec3::new(0.0, 1.5, 1.0),
                    },
                }
                .at(&look.at);
                assert!(body.top.distance(outline.top) < 1e-3, "{body:?}");
                assert!(body.axis.1.distance(outline.axis.1) < 1e-3, "{body:?}");
            }
        }
        println!("{scale:?} {clip:?}: {inside:?} im Bett, {busy} dabei, {glides} gleitend");
        assert!(busy > 5);
        match full {
            true => assert!(inside.iter().all(|n| *n > 15) && glides == 0),
            false => assert_eq!(inside, [0, 0]),
        }
    }
}

/// Wer als Erster nach `from` mit `tag` anfängt, und von wann bis wann.
fn sitter(tag: &str, from: SimTime) -> (AgentId, SimTime, SimTime) {
    let args = crate::args::parse(std::iter::empty()).unwrap();
    let (content, mut sim, _) = crate::load(&args, from).unwrap();
    loop {
        assert!(sim.now() < from + SimTime::TICKS_PER_DAY, "niemand");
        sim.run_until(sim.now() + 60, true);
        for v in CurrentScene::at(&sim, &content, 0.0).0.agents {
            let action = v.action.filter(|a| a.tag == tag && a.started_at > from);
            if let Some(a) = action {
                return (v.agent, a.started_at, a.ends_at);
            }
        }
    }
}

/// `mini` bei 1×, 2 s bevor sich `who` um `starts` setzt, auf Wunsch mit ihm in LOD 0.
fn before_sitting(who: AgentId, starts: SimTime, full: bool) -> App {
    let from = SimTime(starts.ticks() - 7_200);
    let set = resting_set();
    let mut app = town_swapped(from, TimeScale::X1, solid_set, set, |_, mut sim| {
        while sim.now() + 60 < starts {
            sim.run_until((sim.now() + 20).min(SimTime(starts.ticks() - 60)), true);
            if full {
                // Unterwegs geht es nicht immer.
                let _ = sim.set_full_for_test(who);
            }
        }
        sim
    });
    from_above(&mut app);
    app
}

/// Ein Bild von einem Bewohner.
struct Shot {
    t: f64,
    /// Wie die Szene ihn ohne Platz und Gleiten zeigt.
    raw: AgentVisual,
    v: AgentVisual,
    look: Look,
    gliding: bool,
    body: Body,
}

impl Shot {
    fn next(app: &mut App, who: AgentId) -> Self {
        app.update();
        let look = looks(app).remove(&who).unwrap();
        let world = app.world();
        let of = |scene: &Scene| {
            let v = scene.agents.iter().find(|v| v.agent == who);
            v.unwrap().clone()
        };
        let (sim, clock) = (world.resource::<Sim>(), world.resource::<Clockwork>());
        let v = of(scene(world));
        Self {
            t: scene_time(sim.0.now(), clock.fraction()),
            raw: of(&raw(world)),
            body: world.resource::<Figures>().body(&v),
            v,
            look,
            gliding: world.resource::<Glide>().way(who).is_some(),
        }
    }

    fn pose(&self) -> Pose {
        self.look.want.unwrap()
    }

    /// Wie sehr `clip` zu sehen ist.
    fn weight(&self, clip: Clip) -> f32 {
        let plays = [Some(self.pose().play), self.pose().fading];
        let of = plays.into_iter().flatten().filter(|p| p.clip == clip);
        of.map(|p| p.weight).sum()
    }

    /// Wie weit er seit `last` kam, ohne dass sich die Beine bewegten (Meter). Sobald er mehr
    /// als rückt, muss er wenigstens anfangen zu gehen.
    fn slides(&self, last: &Self) -> f32 {
        let step = (self.look.at.translation).distance(last.look.at.translation);
        let clip = self.pose().play.clip;
        let goes = clip == Clip::Walk;
        assert!(step < 5e-3 || goes, "{}: {step} m mit {clip:?}", self.t);
        step * (1.0 - self.weight(Clip::Walk))
    }
}

/// So weit rutscht in LOD 0 höchstens, wer nach dem Sitzen losgeht: Bei 1,875 m/s kommt er in
/// den 0,2 s, in denen das Gehen einblendet, 0,38 m weit, im Mittel bei halbem Gewicht.
const MAX_SLIDE: f32 = 0.25;

/// Sofa und Toilette von der Ankunft bis zum Weggehen: Zwischen dem ersten Bild vom Hinsetzen
/// und `ends_at` rührt sich der Fußpunkt nicht, danach geht niemand mehr sitzend, und wer
/// losgeht, bewegt dabei vom ersten Bild an die Beine. Auf echten Wegen geht auch niemand ins Polster oder dreht sich in einem Bild um. Der erste an der
/// Toilette kommt 2 s zu spät und setzt sich trotzdem ganz.
#[test]
fn hinsetzen_und_aufstehen() {
    let (mut again, mut leaving) = (0, 0);
    for (tag, from) in [
        ("toilet_sit", SimTime::at(1, 3, 0)),
        ("toilet_sit", SimTime::at(1, 4, 20)),
        ("sit_relax", SimTime::at(1, 8, 40)),
        ("sit_relax", SimTime::at(1, 8, 30)),
    ] {
        let (who, starts, ends) = sitter(tag, from);
        for full in [true, false] {
            let mut app = before_sitting(who, starts, full);
            let mut stages: Vec<Clip> = Vec::new();
            let mut place = None;
            let mut last: Option<Shot> = None;
            let (mut skipped, mut heights) = (false, Vec::new());
            let (mut slid, mut left) = (0.0, false);
            loop {
                let shot = Shot::next(&mut app, who);
                assert_eq!(app.world().resource::<Sim>().0.body(who).is_some(), full);
                let (t, pose) = (shot.t, shot.pose());
                if t > ends.ticks() as f64 + 45.0 {
                    break;
                }
                if pose.play.clip == Clip::Sit && pose.fading.is_none() && !skipped {
                    skipped = true;
                    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
                    sim.run_until(SimTime(ends.ticks() - 60), true);
                    last = None;
                    continue;
                }
                if t < ends.ticks() as f64 && stages.last() != Some(&pose.play.clip) {
                    stages.push(pose.play.clip);
                }
                let foot = shot.look.at.translation;
                if pose.play.clip == Clip::SitDown {
                    place.get_or_insert(shot.look.at);
                }
                if let Some(place) = place
                    && t < ends.ticks() as f64
                {
                    assert_eq!(shot.look.at, place, "{tag} {t}");
                    assert!(!shot.gliding);
                }
                if t >= ends.ticks() as f64 {
                    assert_eq!(shot.weight(Clip::Sit), 0.0, "{tag} {t}");
                    // Der erste auf dem Sofa setzt sich gleich noch einmal, von vorn.
                    if pose.play.clip == Clip::SitDown {
                        assert!(pose.play.seconds < 0.3, "{pose:?}");
                        again += 1;
                        break;
                    }
                    let last = last.as_ref().unwrap();
                    if last.weight(Clip::Walk) < 1.0 && !left {
                        slid += shot.slides(last);
                    } else {
                        // Was nach dem Losgehen kommt, zählt nicht.
                        left = true;
                    }
                    if last.t < ends.ticks() as f64 {
                        assert_eq!(last.pose().play.clip, Clip::StandUp);
                        assert!(last.pose().play.seconds > 1.0 - 1.5 / 60.0);
                    }
                }
                if let Some(last) = &last {
                    let turn = (shot.v.yaw - last.v.yaw + 180.0).rem_euclid(360.0) - 180.0;
                    let arrives = t < ends.ticks() as f64 && shot.v.walked.is_none();
                    assert!(!arrives || turn.abs() < 25.0, "{tag} {t}: {turn}°");
                    let step = foot.distance(last.look.at.translation);
                    assert!(!full || step < 0.1, "{tag} {t}: {step} m");
                    // Das Schild sinkt und steigt ohne Sprung.
                    let drop = (shot.body.top.y - last.body.top.y).abs();
                    let low = place.is_some() && t < ends.ticks() as f64;
                    assert!(!low || drop < 0.05, "{tag} {t}: {drop} m");
                    heights.push(shot.body.top.y - shot.v.position.y);
                }
                // Das Polster reicht bis 0,40 m vor die Mitte, der Fußpunkt liegt bei 0,46.
                if let Some(spot) = app.world().resource::<Moves>().tracks[&who].seen.spot
                    && full
                    && tag == "sit_relax"
                {
                    // Beim Umdrehen holt er höchstens noch den Schritt nach, mit dem er kam.
                    let off = foot.distance(spot.foot(LEG));
                    assert!(off < if shot.gliding { 0.07 } else { 1e-3 }, "{t}: {off}");
                }
                last = Some(shot);
            }
            println!("{tag}, LOD 0 {full}: {slid:.2} m gerutscht, geht {left}");
            assert!(!full || slid < MAX_SLIDE, "{tag}: {slid} m");
            leaving += u32::from(full && left);
            let end = [Clip::SitDown, Clip::Sit, Clip::StandUp];
            assert!(stages.ends_with(&end), "{tag} {full}: {stages:?}");
            assert!(
                heights.iter().any(|h| (h - 1.5).abs() < 1e-3),
                "{heights:?}"
            );
        }
    }
    assert_eq!((again, leaving), (2, 3));
}

/// Mitten im Hinsetzen und im Aufstehen geladen, zeigt schon das erste Bild die richtige
/// Stelle, ohne Überblenden. Eine Aufnahme zeigt dieselbe.
#[test]
fn geladen_mitten_im_uebergang() {
    for (tag, from) in [
        ("toilet_sit", SimTime::at(1, 4, 20)),
        ("sit_relax", SimTime::at(1, 6, 0)),
    ] {
        let (who, starts, ends) = sitter(tag, from);
        for (at, clip, seconds) in [
            (starts + 13, Clip::SitDown, 12.0 / 30.0),
            (SimTime(ends.ticks() - 9), Clip::StandUp, 20.0 / 30.0),
        ] {
            let state = {
                let mut app = town(from, TimeScale::X1);
                let sim = &mut app.world_mut().resource_mut::<Sim>().0;
                sim.run_until(at, true);
                sim.snapshot()
            };
            for held in [false, true] {
                let state = state.clone();
                let load = |registry: &Registry, _| restored(registry, state);
                let start = SimTime::at(1, 0, 0);
                let scale = TimeScale::X1;
                let mut app = town_swapped(start, scale, solid_set, mini_set(), load);
                clock(&mut app).held = held;
                app.update();
                let world = app.world_mut();
                let mut roots = world.query::<(&FigureRoot, &Puppet)>();
                let first = roots.iter(world).find(|(root, _)| root.agent == who);
                let pose = first.unwrap().1.want.unwrap();
                assert_eq!((pose.play.clip, pose.play.weight), (clip, 1.0), "{tag}");
                assert!(pose.fading.is_none(), "{tag}");
                // Höchstens zwei Ticks Takt sind seither vergangen.
                let late = pose.play.seconds - seconds;
                assert!((-1e-3..0.07).contains(&late), "{tag} {held}: {late} s");
            }
        }
    }
}

/// Der gespeicherte Stand als neue Simulation.
fn restored(registry: &Registry, state: city_sim::save::SimState) -> SimWorld {
    let (def, plan) = (
        registry.district("mini").unwrap(),
        registry.district_layout("mini").unwrap(),
    );
    let (graybox, furnishing) = furnish_registry(registry, "mini").unwrap();
    let geometry = city_graybox::nav_geometry(def, plan, &graybox, &furnishing);
    let nav = Some((Arc::new(GridBackend) as _, geometry));
    SimWorld::restore(state, registry, nav).unwrap().0
}

/// Wer sich nach `from` mit `tag` hinsetzt und nach einem Abbruch zur Zeit `quits` sofort
/// losgeht, und von wann bis wann er säße.
fn quitter(
    tag: &str,
    mut from: SimTime,
    quits: impl Fn(SimTime, SimTime) -> SimTime,
) -> (AgentId, SimTime, SimTime) {
    let args = crate::args::parse(std::iter::empty()).unwrap();
    for _ in 0..50 {
        let (who, starts, ends) = sitter(tag, from);
        let (content, mut sim, _) = crate::load(&args, from).unwrap();
        sim.run_until(quits(starts, ends), true);
        let soon = sim.now() + 1;
        assert!(sim.strand_agent_for_test(who, soon));
        let spot = |sim: &SimWorld| {
            let agents = CurrentScene::at(sim, &content, 0.0).0.agents;
            let v = agents.into_iter().find(|v| v.agent == who)?;
            v.walked?;
            Some(Vec3::new(v.position.x, v.position.y, v.position.z))
        };
        sim.run_until(soon + 2, true);
        let first = spot(&sim);
        sim.run_until(soon + 3, true);
        // Wer spät dran ist, läuft fast doppelt so schnell. MAX_SLIDE gilt fürs Gehen.
        if let (Some(a), Some(b)) = (first, spot(&sim))
            && a.distance(b) < 0.07
        {
            return (who, starts, ends);
        }
        from = starts;
    }
    panic!("niemand geht nach einem Abbruch los");
}

/// Bricht jemand mitten im Hinsetzen, im Sitzen oder im Aufstehen ab, bleibt die Haltung kurz
/// stehen und blendet dann in 0,2 s aus, ohne sich weiterzubewegen. Ganz hingesetzt sieht man
/// ihn nicht mehr. An der Toilette geht er gleich los und blendet direkt ins Gehen. Auf dem Sofa
/// ruht er einen Tick später weiter, dort springt nichts.
#[test]
fn abbruch_mitten_im_uebergang() {
    let mid = |starts: SimTime, ends: SimTime, clip| match clip {
        Clip::SitDown => starts + 16,
        Clip::Sit => starts + 200,
        _ => SimTime(ends.ticks() - 16),
    };
    for (tag, clip) in ["sit_relax", "toilet_sit"]
        .into_iter()
        .flat_map(|tag| [Clip::SitDown, Clip::Sit, Clip::StandUp].map(|clip| (tag, clip)))
    {
        let goes = tag == "toilet_sit";
        // Auf dem Sofa jemand, der danach ohnehin weiter ruht.
        let from = match goes {
            true => SimTime::at(1, 6, 0),
            false => SimTime::at(1, 8, 40),
        };
        let (who, starts, ends) = match goes {
            true => quitter(tag, from, |starts, ends| mid(starts, ends, clip)),
            false => sitter(tag, from),
        };
        for full in [true, false] {
            let what = format!("{tag} {clip:?}, LOD 0 {full}");
            let mut app = before_sitting(who, starts, full);
            let mut shot = Shot::next(&mut app, who);
            loop {
                let pose = shot.pose();
                let far = shot.t >= mid(starts, ends, clip).ticks() as f64;
                if far && pose.play.clip == clip && pose.fading.is_none() {
                    break;
                }
                if clip == Clip::StandUp && pose.play.clip == Clip::Sit && pose.fading.is_none() {
                    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
                    sim.run_until(SimTime(ends.ticks() - 60), true);
                }
                assert!(shot.t < ends.ticks() as f64, "{what}");
                shot = Shot::next(&mut app, who);
            }
            let sim = &mut app.world_mut().resource_mut::<Sim>().0;
            let soon = sim.now() + 1;
            assert!(sim.strand_agent_for_test(who, soon));
            let mut again = false;
            let (mut frozen, mut held, mut out, mut moving, mut slid) = (None, 0, 0, 0, 0.0);
            for _ in 0..40 {
                let last = std::mem::replace(&mut shot, Shot::next(&mut app, who));
                let pose = shot.pose();
                let action = shot.raw.action.as_ref();
                if action.is_some_and(|a| a.started_at >= soon) {
                    // Auf dem Sofa ruht er gleich weiter: ohne Sprung, wo er war.
                    let (now, before) = (pose.play, last.pose().play);
                    let step = now.seconds - before.seconds;
                    match clip {
                        _ if out >= 10 => {}
                        Clip::SitDown => assert!(now.clip == clip && (0.0..0.05).contains(&step)),
                        Clip::Sit => assert!(now.clip == clip && pose.fading.is_none()),
                        _ => assert!(now.clip == Clip::SitDown && now.seconds < 0.05),
                    }
                    again = true;
                    break;
                }
                if shot.raw.action.is_some() {
                    continue;
                }
                if last.weight(Clip::Walk) < 1.0 {
                    slid += shot.slides(&last);
                }
                let plays = [Some(pose.play), pose.fading].into_iter().flatten();
                if let Some(old) = plays.into_iter().find(|p| p.clip == clip) {
                    // Nur das Sitzen atmet weiter.
                    let still = *frozen.get_or_insert(old.seconds) == old.seconds;
                    assert!(still || clip == Clip::Sit, "{what}");
                    if pose.play.clip == clip {
                        assert!(out == 0 && shot.v.walked.is_none(), "{what}");
                        held += 1;
                    } else {
                        out += 1;
                        moving += u32::from(shot.v.walked.is_some());
                    }
                }
                if clip != Clip::Sit {
                    assert_eq!(shot.weight(Clip::Sit), 0.0);
                }
            }
            println!(
                "{what}: {held} Bilder still, {out} aus, {moving} im Gehen, {slid:.2} m, wieder {again}"
            );
            assert!(
                again != goes && (again || (10..=12).contains(&out)),
                "{what}: {out}"
            );
            assert_eq!(moving > 0, goes, "{what}");
            assert!(!full || slid < MAX_SLIDE, "{what}: {slid} m");
            // Drei Ticks, wenn er stehen bleibt.
            assert!((1..=7).contains(&held), "{what}: {held}");
        }
    }
}
