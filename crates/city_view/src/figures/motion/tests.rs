//! Durch die App mit der Mini-Figur aus den Tests des Lesers, ohne Dateien und ohne
//! Grafikkarte.
//!
//! In jedem ihrer Clips dreht sich der Arm in 1 s gleichmäßig von 0 auf 120°. Am Winkel
//! liest man also ab, wie weit der Clip ist.

use std::collections::BTreeSet;

use bevy::mesh::skinning::SkinnedMesh;
use city_core::{SimTime, TimeScale};
use city_scene::{Posture, Scene};

use super::*;
use crate::bridge::Content;
use crate::camera::{CamPoint, FlyCam};
use crate::figures::cost::tests::{Counted, counting};
use crate::figures::show::{FigurePart, FigureRoot};
use crate::figures::tests::mini_set;
use crate::graybox::ViewCut;
use crate::light::tests::town_of;
use crate::models::{ModelSet, tests::solid_set};

/// Kennwerte der Mini-Clips, für Männer und Frauen gleich.
const WALK_STRIDE: f32 = 1.355;
const JOG_STRIDE: f32 = 4.2;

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
                assert!((look.seconds() - pose.play.seconds).abs() < 1e-3);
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
    let mut ways: BTreeMap<(AgentId, &str), f32> = BTreeMap::new();
    for _ in 0..3_000 {
        app.update();
        let now = looks(&mut app);
        for (agent, look) in &now {
            assert!(look.paused, "{agent:?}: Bevys Uhr läuft");
            // Nur wer in beiden Bildern allein diesen Clip zeigt.
            let alone = |l: &Look| l.want.filter(|p| p.fading.is_none()).map(|p| p.play.clip);
            let Some(old) = last.get(agent) else {
                continue;
            };
            let (gait, before) = (alone(look), alone(old));
            let stride = match gait {
                Some(Clip::Walk) if before == gait => WALK_STRIDE,
                Some(Clip::Jog) if before == gait => JOG_STRIDE,
                _ => continue,
            };
            let way = look.at.translation.xz().distance(old.at.translation.xz());
            let turned = (look.seconds() - old.seconds()).rem_euclid(1.0);
            let off = (turned - way / stride).rem_euclid(1.0);
            // Schneller als drei Durchläufe je Sekunde bewegt niemand die Beine.
            if way / stride * 60.0 < 3.0 {
                assert!(off.min(1.0 - off) < 2e-3, "{agent:?}: {turned}, {way} m");
                *ways.entry((*agent, gait.unwrap().name())).or_default() += way;
            }
        }
        last = now;
    }
    println!("{ways:?}");
    for gait in [Clip::Walk, Clip::Jog] {
        let far = ways
            .iter()
            .filter(|((_, g), way)| *g == gait.name() && **way > 2.0);
        assert!(far.count() > 0, "niemand mit {gait:?}");
    }
}

/// Wen man nicht sehen kann, für den laufen keine Clips: hinter dem Schnitt, außerhalb des
/// Sichtkegels und solange er Kapsel ist. Kommt er zurück, stimmt schon das erste Bild.
#[test]
fn verborgene_ohne_clips() {
    let mut app = town(SimTime::at(1, 6, 25), TimeScale::X1);
    let (mut cut, mut away, mut capsule, mut back) = (0, 0, 0, 0);
    let mut last: BTreeMap<AgentId, Look> = BTreeMap::new();
    for i in 0..1_200 {
        if i % 40 == 0 {
            app.world_mut().resource_mut::<ViewCut>().floor = [None, Some(0)][i / 40 % 2];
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
            let stands = v.is_some_and(|v| v.posture == Posture::Standing);
            let in_cut = v.is_some_and(|v| crate::agents::capsule_shown(shown, v));
            assert_eq!(look.want.is_some(), stands && in_cut);
            if stands && in_cut && !looks_away {
                assert!(look.clips > 0, "{agent:?}");
                let pose = look.want.unwrap();
                let plays = [Some(pose.play), pose.fading];
                let seconds = plays.iter().flatten().map(|p| p.weight * p.seconds);
                let seconds: f32 = seconds.sum();
                assert!((look.seconds() - seconds).abs() < 1e-3, "{agent:?}");
                back += usize::from(last.get(agent).is_some_and(|l| l.clips == 0));
                continue;
            }
            assert_eq!(look.clips, 0, "{agent:?}");
            if let Some(old) = last.get(agent) {
                assert_eq!(look.bones, old.bones, "{agent:?}");
            }
            cut += usize::from(stands && !in_cut);
            away += usize::from(stands && in_cut);
            capsule += usize::from(!stands);
        }
        last = now;
    }
    println!("{cut} hinter dem Schnitt, {away} außer Sicht, {capsule} Kapsel, {back} zurück");
    assert!(cut > 500 && away > 500 && capsule > 100 && back > 20);
}

/// Wer sitzt oder liegt, ist eine Kapsel und bleibt genau, wo die Szene ihn zeigt. Steht er
/// auf, erscheint seine Figur stehend oder gehend am Boden, nie noch halb im Liegen.
#[test]
fn sitzende_bleiben_kapseln_am_slot() {
    let mut app = town(SimTime::at(1, 6, 0), TimeScale::X5);
    let (mut resting, mut risen) = (0, 0);
    let mut lying = BTreeSet::new();
    for _ in 0..3_000 {
        app.update();
        let now = looks(&mut app);
        let world = app.world();
        let glide = world.resource::<Glide>();
        for (v, raw) in scene(world).agents.iter().zip(&raw(world).agents) {
            assert_eq!(v.agent, raw.agent);
            if v.posture != Posture::Standing {
                lying.insert(v.agent);
                // In der Lücke zwischen zwei Aufgaben hält ihn schon das Gleiten fest.
                if raw.posture != Posture::Standing && glide.way(v.agent).is_none() {
                    assert_eq!(v.position, raw.position, "{}", v.label);
                    assert_eq!(v.yaw, raw.yaw, "{}", v.label);
                    resting += 1;
                }
                continue;
            }
            if lying.remove(&v.agent) {
                let look = &now[&v.agent];
                let pose = look.want.unwrap();
                for play in [Some(pose.play), pose.fading].into_iter().flatten() {
                    assert!(!matches!(play.clip, Clip::Lie | Clip::Sit), "{}", v.label);
                }
                assert_eq!(look.at.translation.y, v.position.y);
                risen += 1;
            }
        }
    }
    println!("{resting} mal in Ruhe, {risen} mal aufgestanden");
    assert!(resting > 5_000 && risen > 5);
}

/// Unter der Dusche steht die Figur auf dem Boden der Wanne, die Szene behält den Slot. Vor
/// dem Fernseher steht sie, wo die Kapsel säße. Ohne freie Spalte in der Lichttextur bleibt
/// dort die sitzende Kapsel.
#[test]
fn stehende_plaetze() {
    let find = |app: &App, tag: &str| {
        let raw = raw(app.world()).agents;
        let tag = |v: &AgentVisual| v.action.as_ref().is_some_and(|a| a.tag == tag);
        raw.into_iter().find(tag)
    };
    let run = |tag: &str, columns: Option<usize>| {
        let mut app = town_of(SimTime::at(1, 3, 0), TimeScale::X5, solid_set, mini_set());
        from_above(&mut app);
        clock(&mut app).held = true;
        if let Some(columns) = columns {
            let world = app.world_mut();
            let mut light = FigureLight::new(&mut world.resource_mut::<Assets<Image>>(), columns);
            light.claim();
            world.insert_resource(light);
            world.insert_resource(Figures::default());
        }
        while find(&app, tag).is_none() {
            let sim = &mut app.world_mut().resource_mut::<Sim>().0;
            let next = sim.now() + SimTime::TICKS_PER_MINUTE;
            assert!(next < SimTime::at(3, 0, 0), "niemand mit {tag}");
            sim.run_until(next, true);
        }
        app.update();
        app.update();
        let raw = find(&app, tag).unwrap();
        let v = scene(app.world()).agents.iter();
        let v = v.clone().find(|v| v.agent == raw.agent).unwrap().clone();
        assert_eq!((v.position, v.yaw), (raw.position, raw.yaw));
        let figure = looks(&mut app).remove(&v.agent);
        let shown = app.world().resource::<Figures>().lift(v.agent);
        (raw, v, figure, shown)
    };
    for (tag, lift, posture) in [
        ("shower_stand", 0.07, Posture::Standing),
        ("sit_watch", 0.0, Posture::Sitting),
    ] {
        let (raw, v, figure, shown) = run(tag, None);
        assert_eq!((raw.posture, v.posture), (posture, Posture::Standing));
        let height = figure.unwrap().at.translation.y - v.position.y;
        assert!((height - lift).abs() < 1e-5, "{tag}: {height}");
        assert_eq!(shown, lift, "Schild und Fadenkreuz");
    }
    let (raw, v, figure, shown) = run("sit_watch", Some(1));
    assert_eq!(v, raw);
    assert!(figure.is_none() && shown == 0.0);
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
        ("sit_watch", SimTime::at(1, 9, 0)),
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
                let foot = track.spot().map(|spot| spot.foot(1.0));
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

/// Wer schon als Figur zu sehen ist und duscht, steigt auf den Boden der Wanne und danach
/// wieder herunter. Schild und Fadenkreuz erfahren in jedem Bild dieselbe Höhe.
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
            let lift = figures.lift(v.agent);
            let real = now[&v.agent].at.translation.y - v.position.y;
            assert!((lift - real).abs() < 1e-5, "{}: {lift}, {real}", v.label);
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
            // Wer sich inzwischen gesetzt hat, ist Kapsel.
            if now.want.is_some() {
                assert_eq!(now.clips > 0, runs, "{agent:?}: {outside} m daneben");
                seen += 1;
            }
        }
    }
    assert!(seen > 15, "{seen}");
}
