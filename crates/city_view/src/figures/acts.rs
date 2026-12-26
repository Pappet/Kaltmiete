//! Welche Clips eine Figur bei einer Tätigkeit zeigt und wo sie dabei steht.
//!
//! Die Tabelle [`ACTS`] ordnet jedem Animations-Tag des Contents eine [`Motion`] zu,
//! [`play`] macht daraus Clip und Zeit. Ergibt sich dabei nichts (`None`), zeigt die Figur,
//! was [`super::pose`] ohne Tätigkeit zeigt: Sitzen und Liegen am Platz
//! ([`super::seats`]), sonst Stehen mit `Idle_Loop`.
//!
//! **Der Tag zählt vor der Haltung am Slot.** Wer das Bett repariert, nutzt den Slot zum
//! Schlafen, kniet aber daneben ([`site`]).
//!
//! Zeiten folgen denselben Regeln wie beim Gehen und Stehen:
//!
//! | Stufe | Verhalten |
//! | --- | --- |
//! | Pause | alles steht |
//! | 1× | Clips in Echtzeit, Gesten mit Pausen dazwischen |
//! | 5× | ebenso in Echtzeit, aber nur Gesten, die ganz hineinpassen: Hier blendet nichts über |
//! | ab 20× | feste Posen, keine Gesten |
//! | Aufnahme | nur aus Tick, ID und Tätigkeit, wie bei 1× |
//!
//! Fehlt ein Clip, weil die Figuren von einem älteren Bau stammen, steht die Figur dabei;
//! [`missing`] sagt es beim Start.
//!
//! Vorläufig, Frage an Peter: `Interact` als Notbehelf am Herd, am Wasserhahn und an der
//! Kasse, die Clips zum Suchen von Pfand und dass bei Gegenständen in der Hand nichts zu
//! sehen ist.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use city_content::SlotPose;
use city_core::hash::splitmix64;
use city_core::{AgentId, SimTime, TimeScale};
use city_graybox::coords::{floor_elevation_mm, mm_to_meters};
use city_graybox::{Placement, SlotPlacement};
use city_scene::{VisualAction, yaw_of};

use super::pose::Now;
use crate::bridge::X1_TICKS;

/// Schneller spielt keine Geste, auch wenn sie sonst nicht in die Zeit passt.
const MAX_SPEED: f64 = 2.0;
/// Kürzeste Pause zwischen zwei Gesten (Echtsekunden).
const PAUSE_SECONDS: f64 = 1.5;
/// So viel länger ist sie höchstens, je nach Bewohner.
const PAUSE_SPREAD: f64 = 2.0;
/// Trennt den Versatz je Bewohner von anderen Zahlen aus demselben Mischer.
const SALT: u64 = 0x6163_7473_0000_0000;

/// Clips für Tätigkeiten. Keiner davon ist Pflicht.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Clip {
    Kneel,
    Consume,
    FoldArms,
    Phone,
    Interact,
    Talk,
    PickUp,
}

impl Clip {
    pub const ALL: [Self; 7] = [
        Self::Kneel,
        Self::Consume,
        Self::FoldArms,
        Self::Phone,
        Self::Interact,
        Self::Talk,
        Self::PickUp,
    ];

    /// Name in der Datei, wie ihn `scripts/figures/plan.py` schreibt.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Kneel => "Fixing_Kneeling",
            Self::Consume => "Consume",
            Self::FoldArms => "Idle_FoldArms_Loop",
            Self::Phone => "Idle_TalkingPhone_Loop",
            Self::Interact => "Interact",
            Self::Talk => "Idle_Talking_Loop",
            Self::PickUp => "PickUp_Table",
        }
    }

    /// Läuft ohne Pause weiter. Sonst ist es eine Geste: Sie beginnt und endet im Stehen.
    pub const fn loops(self) -> bool {
        match self {
            Self::Kneel | Self::FoldArms | Self::Phone | Self::Talk => true,
            Self::Consume | Self::Interact | Self::PickUp => false,
        }
    }
}

/// Was bei einem Tag zu sehen ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// Die Haltung sagt der Platz ([`super::seats`]).
    Seat,
    /// Stehen.
    Stand,
    /// Ein Clip ohne Pause.
    Loop(Clip),
    /// Warten: mit verschränkten Armen oder am Telefon, je Bewohner.
    Wait,
    /// Eine Geste, dazwischen ein Clip ohne Pause oder Stehen.
    Gesture(Clip, Option<Clip>),
}

/// Alle Tags aus `interactions.ron`. `tests::jeder_tag_steht_in_der_tabelle` hält die
/// beiden zusammen.
const ACTS: [(&str, Motion); 20] = [
    ("sleep_lie", Motion::Seat),
    ("sit_relax", Motion::Seat),
    ("toilet_sit", Motion::Seat),
    ("shower_stand", Motion::Seat),
    // Vor dem Fernseher gibt es keinen Sitz.
    ("sit_watch", Motion::Loop(Clip::FoldArms)),
    ("repair", Motion::Loop(Clip::Kneel)),
    ("eat_stand", Motion::Gesture(Clip::Consume, None)),
    ("drink_stand", Motion::Gesture(Clip::Consume, None)),
    ("drink", Motion::Gesture(Clip::Consume, None)),
    ("stand_wait", Motion::Wait),
    (
        "counter_serve",
        Motion::Gesture(Clip::Interact, Some(Clip::Talk)),
    ),
    (
        "counter_buy",
        Motion::Gesture(Clip::Interact, Some(Clip::Talk)),
    ),
    ("cook_stand", Motion::Gesture(Clip::Interact, None)),
    ("oven_bake", Motion::Gesture(Clip::Interact, None)),
    ("wash_stand", Motion::Gesture(Clip::Interact, None)),
    ("pick_up", Motion::Gesture(Clip::PickUp, None)),
    ("put_down", Motion::Gesture(Clip::PickUp, None)),
    // Der Mülleimer ist gut 1 m hoch, hinein greift man wie auf einen Tisch.
    ("search_bin", Motion::Gesture(Clip::PickUp, None)),
    // Leergut liegt am Boden. Einen Clip zum Bücken gibt es nicht, `PickUp_Table` griffe in
    // Tischhöhe ins Leere.
    ("search_ground", Motion::Loop(Clip::Kneel)),
    // Arbeitsplätze liegen in der Außenwelt, dort sieht man niemanden.
    ("work_abstract", Motion::Stand),
];

fn entry(tag: &str) -> Option<Motion> {
    ACTS.iter().find(|(t, _)| *t == tag).map(|(_, m)| *m)
}

/// Was bei dieser Tätigkeit zu sehen ist; bei einem unbekannten Tag Stehen
/// ([`Unknown`] meldet ihn).
pub fn motion(action: &VisualAction) -> Motion {
    // Lose oder in der Hand: Aufheben und Ablegen dauern bei 1× höchstens 0,33 s. Für
    // Getränke gilt vorerst dasselbe, obwohl sie 8 bis 20 s brauchen.
    if action.object_type.is_none() {
        return Motion::Stand;
    }
    entry(&action.tag).unwrap_or(Motion::Stand)
}

/// Unbekannte Tags, die schon gemeldet sind.
#[derive(Clone, Debug, Default)]
pub struct Unknown(BTreeSet<String>);

impl Unknown {
    /// Die Meldung für stderr, je unbekanntem Tag nur beim ersten Mal.
    pub fn note(&mut self, tag: &str) -> Option<String> {
        if entry(tag).is_some() || !self.0.insert(tag.to_owned()) {
            return None;
        }
        Some(format!(
            "Animations-Tag `{tag}` kennt die Ansicht nicht, die Figuren stehen dabei nur."
        ))
    }
}

/// Wo die Figur bei einer Tätigkeit steht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    /// Am Slot, oder wohin [`super::seats`] ihn verschiebt.
    Slot,
    /// Vor dem Möbel ([`beside`]): Der Slot liegt darauf und ist zum Sitzen oder Liegen da,
    /// die Tätigkeit braucht aber jemanden auf den Beinen.
    Access,
}

/// Standort zu einem Tag an einem Slot mit der Haltung `pose`.
pub fn site(tag: &str, pose: SlotPose) -> Site {
    let resting = matches!(pose, SlotPose::Sit | SlotPose::Lie);
    // Vor dem Fernseher heißt der Slot nur so, er liegt frei im Raum.
    let seated = matches!(entry(tag), Some(Motion::Seat)) || tag == "sit_watch";
    match resting && !seated {
        true => Site::Access,
        false => Site::Slot,
    }
}

/// Fußpunkt am Boden (Meter) und Blick (Grad wie `AgentVisual::yaw`) am ersten Zugangspunkt
/// eines Slots, zur Mitte des Möbels hin. Am Bett ist das das Fußende.
pub fn beside(p: &Placement, slot: &SlotPlacement) -> Option<(Vec3, f32)> {
    let &[x, y] = slot.access_mm.first()?;
    let foot: Vec3 = [x, floor_elevation_mm(p.floor), y].map(mm_to_meters).into();
    let toward = city_core::Vec3::new(
        mm_to_meters(p.pose.x_mm - x),
        0.0,
        mm_to_meters(p.pose.y_mm - y),
    );
    Some((foot, yaw_of(toward)?))
}

/// Länge der vorhandenen Clips in Sekunden, je Geschlecht.
#[derive(Clone, Debug, Default)]
pub struct Lengths(BTreeMap<Clip, f64>);

impl Lengths {
    /// Aus Name und Länge aller Clips einer Datei; andere als [`Clip::ALL`] zählen nicht.
    pub fn new<'a>(clips: impl IntoIterator<Item = (&'a str, f32)>) -> Self {
        let known = |name: &str| Clip::ALL.into_iter().find(|c| c.name() == name);
        let clips = clips.into_iter();
        let usable = clips.filter(|(_, seconds)| seconds.is_finite() && *seconds > 0.0);
        Self(
            usable
                .filter_map(|(name, seconds)| Some((known(name)?, seconds.into())))
                .collect(),
        )
    }

    fn of(&self, clip: Clip) -> Option<f64> {
        self.0.get(&clip).copied()
    }
}

/// Die Zeile für stderr, wenn der Datei `file` Clips für Tätigkeiten fehlen.
pub fn missing(lengths: &Lengths, file: &str) -> Option<String> {
    let gone = Clip::ALL.into_iter().filter(|c| lengths.of(*c).is_none());
    let gone: Vec<&str> = gone.map(Clip::name).collect();
    (!gone.is_empty()).then(|| {
        format!(
            "In {file} fehlen {}: Bei diesen Tätigkeiten stehen die Figuren nur. \
             ./scripts/build-figures.sh baut die Datei neu.",
            gone.join(", ")
        )
    })
}

/// Uhr einer laufenden Tätigkeit. Bei 1× und 5× läuft sie in Echtzeit, in Pause und ab 20×
/// steht sie; so springt beim Wechsel der Stufe nichts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    started_at: SimTime,
    /// Echtsekunden seit dem Beginn.
    seconds: f64,
    /// So lange dauert die Tätigkeit nach Plan, wenn die Stufe bleibt (Echtsekunden).
    /// Ändert sich nur mit der Stufe und dem geplanten Ende: Je Bild neu gerechnet,
    /// schwankte es, und eine Geste, die gerade so passt, bräche ab.
    planned: f64,
    scale: TimeScale,
    /// Die Simulation kann es vorziehen.
    ends_at: SimTime,
}

/// Ticks je Echtsekunde; `None`, wenn es kein Tempo gibt.
fn rate(now: &Now) -> Option<f64> {
    let ticks = match (now.held, now.scale) {
        // Aufnahmen hängen weder am Vergleichstempo noch an der Stufe.
        (true, _) => Some(X1_TICKS),
        (false, TimeScale::X1) => Some(now.x1),
        (false, scale) => scale.ticks_per_real_second(),
    };
    ticks.map(f64::from)
}

impl Clock {
    /// Die Uhr in diesem Bild. `last` ist die aus dem letzten, wenn es eine gab; eine
    /// andere Tätigkeit beginnt von vorn. Wer mittendrin erscheint, ist so weit, wie er es
    /// mit dieser Stufe von Anfang an wäre.
    pub fn next(last: Option<&Self>, now: &Now, action: &VisualAction) -> Self {
        let started_at = action.started_at;
        let same = last.filter(|l| !now.held && l.started_at == started_at);
        let seconds = match same {
            Some(last) if now.paused || now.is_still() => last.seconds,
            Some(last) => last.seconds + f64::from(now.seconds),
            None => {
                // Die Szene liegt bis zu einen Tick hinter der Simulation.
                let ticks = (now.t - started_at.ticks() as f64).max(0.0);
                rate(now).map_or(0.0, |rate| ticks / rate)
            }
        };
        let planned = match same {
            Some(l) if (l.scale, l.ends_at) == (now.scale, action.ends_at) => l.planned,
            _ => {
                let from = now.t.max(started_at.ticks() as f64);
                let left = (action.ends_at.ticks() as f64 - from).max(0.0);
                seconds + rate(now).map_or(0.0, |rate| left / rate)
            }
        };
        Self {
            started_at,
            seconds,
            planned,
            scale: now.scale,
            ends_at: action.ends_at,
        }
    }
}

/// Ein Clip an der Stelle `seconds`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Play {
    pub clip: Clip,
    pub seconds: f32,
    /// Bleibt so, bis sich am Bewohner oder am Takt etwas ändert, wie
    /// [`super::pose::Pose::fixed`].
    pub fixed: bool,
}

/// Fester Bruchteil `[0, 1)` je Bewohner.
fn share(agent: AgentId, what: u64) -> f64 {
    splitmix64((u64::from(agent.raw()) ^ SALT).wrapping_add(what << 32)) as f64 / 2_f64.powi(64)
}

/// Clip und Zeit einer Tätigkeit in diesem Bild. `None`: Es gilt, was der Bewohner ohne sie
/// zeigte, also sein Platz oder `Idle_Loop`.
pub fn play(
    agent: AgentId,
    action: &VisualAction,
    clock: &Clock,
    now: &Now,
    lengths: &Lengths,
) -> Option<Play> {
    let shown = |clip, seconds: f64| Play {
        clip,
        seconds: seconds as f32,
        fixed: now.paused || now.held || now.is_still(),
    };
    let rest = |clip: Clip| {
        let length = lengths.of(clip)?;
        // Versetzt, sonst bewegten sich Wartende im Takt.
        let cycle = clock.seconds / length + share(agent, 0);
        Some(shown(clip, cycle.rem_euclid(1.0) * length))
    };
    let (gesture, between) = match motion(action) {
        Motion::Seat | Motion::Stand => return None,
        Motion::Loop(clip) => return rest(clip),
        Motion::Wait if share(agent, 1) < 0.5 => return rest(Clip::FoldArms),
        Motion::Wait => return rest(Clip::Phone),
        Motion::Gesture(gesture, between) => (gesture, between),
    };
    let length = lengths.of(gesture);
    match length.and_then(|length| gesture_at(agent, length, clock, now)) {
        Some(seconds) => Some(shown(gesture, seconds)),
        None => between.and_then(rest),
    }
}

/// Stelle in einer Geste der Länge `length`, `None` in den Pausen und wenn keine passt.
fn gesture_at(agent: AgentId, length: f64, clock: &Clock, now: &Now) -> Option<f64> {
    if now.is_still() && !now.held {
        return None;
    }
    let speed = (length / clock.planned).clamp(1.0, MAX_SPEED);
    // Ist die Zeit selbst dafür zu kurz, bricht die Geste ab. Bei 1× blendet sie dann aus,
    // bei 5× wäre es ein Zucken.
    let cut = length > clock.planned * MAX_SPEED;
    if cut && now.scale == TimeScale::X5 && !now.held {
        return None;
    }
    let took = length / speed;
    let every = took + PAUSE_SECONDS + PAUSE_SPREAD * share(agent, 2);
    let start = (clock.seconds / every).floor() * every;
    // Nach der ersten beginnt nur noch eine, die auch fertig wird.
    if start > 0.0 && start + took > clock.planned {
        return None;
    }
    let into = clock.seconds - start;
    (into < took).then_some(into * speed)
}

#[cfg(test)]
mod tests;
