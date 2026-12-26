//! Bringt die Figuren in Bewegung: Was [`super::pose`] je Bewohner ausrechnet, setzt
//! dieses Modul als Zeit und Gewicht in Bevys Clips.
//!
//! Je Bild in dieser Reihenfolge:
//!
//! 1. [`seat`] sucht vor dem Gleiten den Platz jedes Bewohners ([`super::seats`]). Nur wen
//!    man als Figur sieht, der rückt dorthin.
//! 2. [`super::show`] rechnet nach dem Gleiten die Pose weiter ([`Moves::advance`]), auch
//!    für Verborgene. Wer wieder erscheint, hat deshalb sofort die richtige.
//! 3. [`play`] stellt die Clips, wenn die Kamera steht und bevor Bevy sie auswertet. Bevys
//!    Uhr bewegt nichts, alle Clips sind angehalten.
//!
//! Ausgewertet wird nur, wen man sehen kann, und eine feste Pose nur einmal: Danach laufen
//! keine Clips mehr, und Bevy lässt die Knochen, wie sie sind. Wer verborgen ist, behält
//! die letzte Pose, auch für seinen Schatten.

use std::collections::BTreeMap;
use std::time::Instant;

use bevy::{
    animation::graph::{AnimationGraph, AnimationGraphHandle, AnimationNodeIndex},
    camera::primitives::{Frustum, Sphere},
    prelude::*,
};
use city_core::AgentId;
use city_scene::{AgentVisual, scene_time};

use super::cost::PoseSpent;
use super::pose::{self, Clip, Lengths, Now, Play, Pose, Resident, State};
use super::read::Clips;
use super::seats::{Seen, Spot, Spots, Stance};
use super::show::{Figures, Looks};
use crate::agents::CAPSULE_HEIGHT;
use crate::bridge::{Clockwork, CurrentScene, Sim};
use crate::glide::Glide;
use crate::light::figure::FigureLight;

/// So weit reicht eine Figur von ihrer halben Höhe aus (Meter), auch im Liegen.
const REACH: f32 = 2.0;

/// Die Clips eines Geschlechts, wie Bevy sie abspielt. Alle Outfits teilen sie sich.
#[derive(Clone, Debug)]
pub struct Motion {
    graph: Handle<AnimationGraph>,
    /// Zu [`Clip::ALL`].
    nodes: [AnimationNodeIndex; Clip::ALL.len()],
    lengths: Lengths,
    leg_factor: f32,
}

impl Motion {
    pub fn new(
        clips: &Clips,
        assets: &mut Assets<AnimationClip>,
        graphs: &mut Assets<AnimationGraph>,
    ) -> Self {
        let mut graph = AnimationGraph::new();
        let root = graph.root;
        let nodes = Clip::ALL.map(|clip| {
            // Der Leser lehnt Dateien ab, in denen einer fehlt.
            let clip = assets.add(clips.by_name[clip.name()].clone());
            graph.add_clip(clip, 1.0, root)
        });
        Self {
            graph: graphs.add(graph),
            nodes,
            lengths: Lengths::from(&clips.measures),
            leg_factor: clips.measures.leg_factor,
        }
    }

    /// Was an die Figur gehört, damit [`play`] sie bewegt.
    pub fn puppet(&self, want: Option<Pose>) -> impl Bundle {
        let puppet = Puppet {
            want,
            bones: None,
            nodes: self.nodes,
        };
        let graph = AnimationGraphHandle(self.graph.clone());
        (puppet, AnimationPlayer::default(), graph)
    }
}

/// Was eine Figur zeigen soll und was in ihren Knochen steht.
#[derive(Component, Clone, Debug)]
pub struct Puppet {
    /// `None`, solange sie verborgen ist.
    pub want: Option<Pose>,
    /// Zuletzt ausgewertet.
    bones: Option<Pose>,
    nodes: [AnimationNodeIndex; Clip::ALL.len()],
}

impl Puppet {
    /// Stehen die Glieder schon so? Die Höhe über dem Boden liegt nicht in den Knochen.
    fn has(&self, pose: &Pose) -> bool {
        let limbs = |p: &Pose| (p.play, p.fading);
        self.bones.is_some_and(|b| limbs(&b) == limbs(pose))
    }
}

/// Erinnerung an einen Bewohner von Bild zu Bild.
#[derive(Clone, Debug)]
struct Track {
    seen: Seen,
    state: Option<State>,
}

impl Track {
    /// Platz, an dem die Figur steht. Wer sitzt oder liegt, ist noch eine Kapsel und bleibt
    /// am Slot; seine Figur wartet stehend, bis er aufsteht.
    fn spot(&self) -> Option<&Spot> {
        let spot = self.seen.spot.as_ref();
        spot.filter(|spot| spot.stance() == Stance::Stand)
    }
}

/// Alle Bewohner der Szene, zu denen es eine Figur gibt. Wer in der Szene fehlt
/// (Außenwelt, Tram), fällt heraus und fängt danach neu an.
#[derive(Resource, Debug)]
pub struct Moves {
    spots: Spots,
    tracks: BTreeMap<AgentId, Track>,
}

/// Der Takt, wie ihn die Posen brauchen.
pub fn now(sim: &Sim, clock: &Clockwork, time: &Time<Real>) -> Now {
    Now {
        t: scene_time(sim.0.now(), clock.fraction()),
        seconds: time.delta_secs(),
        scale: clock.scale,
        x1: clock.x1,
        paused: clock.paused,
        held: clock.held,
    }
}

impl Moves {
    pub fn new(spots: Spots) -> Self {
        Self {
            spots,
            tracks: BTreeMap::new(),
        }
    }

    /// Rechnet die Pose eines Bewohners weiter. `v` ist schon geglättet. `None`, wenn es
    /// zu ihm keine Figur gibt.
    pub fn advance(
        &mut self,
        v: &AgentVisual,
        now: &Now,
        glide: &Glide,
        motion: &Motion,
    ) -> Option<Pose> {
        let track = self.tracks.get_mut(&v.agent)?;
        let who = Resident {
            agent: v.agent,
            position: Vec3::new(v.position.x, v.position.y, v.position.z),
            walked: v.walked,
            glide: glide.way(v.agent),
            spot: track.spot(),
        };
        let state = pose::advance(track.state.as_ref(), now, &who, &motion.lengths);
        let pose = state.pose;
        track.state = Some(state);
        Some(pose)
    }
}

/// Sucht den Platz jedes Bewohners und rückt ihn in der Szene dorthin, wenn er dort als
/// Figur erscheint. Läuft vor [`crate::glide::soften`]: Auch der Weg zum Platz gleitet.
pub fn seat(
    (sim, clock): (Res<Sim>, Res<Clockwork>),
    (looks, figures, light): (Res<Looks>, Res<Figures>, Res<FigureLight>),
    mut moves: ResMut<Moves>,
    mut current: ResMut<CurrentScene>,
    mut spent: ResMut<PoseSpent>,
) {
    let start = Instant::now();
    let t = scene_time(sim.0.now(), clock.fraction());
    let mut old = std::mem::take(&mut moves.tracks);
    for v in &mut current.0.agents {
        let Some(look) = looks.of(v) else {
            continue;
        };
        let last = old.remove(&v.agent);
        let seen = last.as_ref().map(|l| &l.seen).filter(|_| !clock.held);
        let track = Track {
            seen: moves.spots.follow(seen, v, t),
            state: last.and_then(|l| l.state),
        };
        // Ohne freie Spalte in der Lichttextur bleibt er Kapsel.
        let has_figure = figures.has(v.agent) || light.has_free();
        if has_figure && track.spot().is_some() {
            track.seen.apply(v, look.motion.leg_factor);
        }
        moves.tracks.insert(v.agent, track);
    }
    spent.own = start.elapsed();
}

/// Stellt die Clips jeder Figur, die man sehen kann. In Aufnahmen auch die der anderen:
/// Ihr Schatten darf nicht davon abhängen, was vorher im Bild war.
pub fn play(
    clock: Res<Clockwork>,
    mut graphs: MessageReader<AssetEvent<AnimationGraph>>,
    mut ready: Local<bool>,
    cams: Query<(&Transform, &Projection), With<Camera3d>>,
    mut puppets: Query<(&Transform, &mut Puppet, &mut AnimationPlayer)>,
    mut spent: ResMut<PoseSpent>,
) {
    let start = Instant::now();
    // Bevy bereitet die Graphen erst im Bild danach auf. Vorher wertet es nichts aus, und
    // eine feste Pose käme nie in die Knochen.
    *ready |= graphs.read().any(|e| matches!(e, AssetEvent::Added { .. }));
    if !*ready {
        return;
    }
    // Bevys eigene Sichtkegel und die Sichtbarkeit sind hier noch die vom letzten Bild. Die
    // Kamera hat keinen Elternknoten.
    let cones: Vec<Frustum> = cams
        .iter()
        .map(|(at, lens)| lens.compute_frustum(&GlobalTransform::from(*at)))
        .collect();
    let in_view = |foot: Vec3| {
        let body = Sphere {
            center: (foot + Vec3::Y * (CAPSULE_HEIGHT / 2.0)).into(),
            radius: REACH,
        };
        cones
            .iter()
            .any(|cone| cone.intersects_sphere(&body, false))
    };
    for (at, mut puppet, mut player) in &mut puppets {
        let want = puppet.want;
        let want = want.filter(|_| clock.held || in_view(at.translation));
        match want {
            Some(pose) if !(pose.fixed && puppet.has(&pose)) => {
                set(&mut player, &puppet.nodes, &pose);
                puppet.bones = Some(pose);
            }
            _ => {
                player.stop_all();
            }
        }
    }
    spent.own += start.elapsed();
}

/// Genau die Clips aus `pose`, angehalten an ihrer Stelle.
fn set(player: &mut AnimationPlayer, nodes: &[AnimationNodeIndex], pose: &Pose) {
    let plays: [Option<Play>; 2] = [Some(pose.play), pose.fading];
    for (clip, &node) in Clip::ALL.into_iter().zip(nodes) {
        match plays.iter().flatten().find(|play| play.clip == clip) {
            Some(play) => {
                let active = player.play(node).pause();
                active.set_seek_time(play.seconds).set_weight(play.weight);
            }
            None => {
                player.stop(node);
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
