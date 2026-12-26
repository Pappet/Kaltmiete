//! Welche Clips eine Figur bei einer Tätigkeit zeigt und wo sie dabei steht.
//!
//! Die Tabelle [`ACTS`] ordnet jedem Animations-Tag des Contents eine [`Motion`] zu,
//! [`advance`] macht daraus Clip und Zeit. Ergibt sich dabei nichts (`None`), zeigt die Figur,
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
//! **Die Uhr beginnt, wenn man die Tätigkeit zum ersten Mal sieht,** nicht mit
//! `started_at`: Wer noch zum Slot geht, während sie schon läuft, holt die erste Geste dort
//! nach. An der Kasse fiele sie sonst ganz in den Weg. Aufnahmen und wer mittendrin in die
//! Szene kommt, kennen die Ankunft nicht und rechnen ab `started_at`.
//!
//! Fehlt ein Clip, weil die Figuren von einem älteren Bau stammen, steht die Figur dabei;
//! [`missing`] sagt es beim Start.
//!
//! Vorläufig, Frage an Peter: `Interact` als Notbehelf am Herd, am Wasserhahn und an der
//! Kasse, die Clips zum Suchen von Pfand und dass bei Gegenständen in der Hand nur das
//! Trinken zu sehen ist. Ebenso, dass Gesten erst am Slot beginnen.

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
    #[cfg(test)]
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
    // Ohne Slot geht es um einen Gegenstand, lose oder in der Hand, auch wenn er in einen
    // Behälter kommt. Aufheben und Ablegen dauern bei 1× höchstens 0,33 s. Nur getrunken
    // wird länger, 8 bis 20 s.
    if action.slot.is_empty() && action.tag != "drink" {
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

/// Ein Clip an der Stelle `seconds`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Play {
    pub clip: Clip,
    pub seconds: f32,
    /// Bleibt so, bis sich am Bewohner oder am Takt etwas ändert, wie
    /// [`super::pose::Pose::fixed`].
    pub fixed: bool,
}

/// Eine Geste und die Pause danach. Ihr Tempo steht mit dem Beginn fest: Würde es mit der
/// Stufe neu gerechnet, spränge sie mittendrin.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Gesture {
    /// Beginn auf der Uhr der Tätigkeit.
    begun: f64,
    /// Sekunden im Clip je Echtsekunde.
    speed: f64,
    /// Dauer in Echtsekunden; 0, wenn keine passte.
    took: f64,
}

impl Gesture {
    /// Die erste einer Tätigkeit, die noch `left` Echtsekunden dauert: notfalls schneller.
    /// Ist die Zeit selbst dafür zu kurz, bricht sie am Ende ab. Bei 1× blendet sie dann
    /// aus, bei 5× wäre es ein Zucken, dort fängt sie nicht an.
    fn first(length: f64, left: f64, now: &Now) -> Self {
        let speed = (length / left).clamp(1.0, MAX_SPEED);
        let cut = length > left * MAX_SPEED;
        let twitch = cut && now.scale == TimeScale::X5 && !now.held;
        Self {
            begun: 0.0,
            speed,
            took: if twitch { 0.0 } else { length / speed },
        }
    }

    /// Jede weitere beginnt nur, wenn sie auch fertig wird.
    fn later(length: f64, begun: f64, left: f64) -> Self {
        Self {
            begun,
            speed: 1.0,
            took: if length <= left { length } else { 0.0 },
        }
    }

    /// Stelle im Clip, `None` in der Pause danach.
    fn at(&self, seconds: f64) -> Option<f64> {
        let into = seconds - self.begun;
        (into < self.took).then_some(into * self.speed)
    }
}

/// Stand eines Bewohners von Bild zu Bild, auch ohne Tätigkeit: Nur so ist klar, ob er
/// gerade am Slot ankommt oder mittendrin erscheint. Wer aus der Szene fällt, verliert ihn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    /// Was zu sehen ist. `None`: Es gilt, was der Bewohner ohne Tätigkeit zeigte, also sein
    /// Platz oder `Idle_Loop`.
    pub play: Option<Play>,
    /// Die Tätigkeit; `None` ohne.
    started_at: Option<SimTime>,
    /// Echtsekunden, seit man sie sieht. In der Pause und ab 20× steht die Uhr.
    seconds: f64,
    gesture: Option<Gesture>,
}

impl State {
    /// Die Stelle in der Geste `length`; dabei beginnt die nächste, wenn es so weit ist.
    fn gesture(&mut self, agent: AgentId, length: f64, left: f64, now: &Now) -> Option<f64> {
        if now.is_still() && !now.held {
            // Danach beginnt nach einer Pause eine neue, statt mittendrin einzusetzen.
            if let Some(running) = &mut self.gesture {
                (running.begun, running.took) = (self.seconds, 0.0);
            }
            return None;
        }
        // Wer mittendrin erscheint, hat die erste schon hinter sich.
        let mut gesture = self
            .gesture
            .unwrap_or_else(|| Gesture::first(length, self.seconds + left, now));
        let every = gesture.took + PAUSE_SECONDS + PAUSE_SPREAD * share(agent, 2);
        let rounds = ((self.seconds - gesture.begun) / every).floor();
        if rounds >= 1.0 {
            let begun = gesture.begun + rounds * every;
            gesture = Gesture::later(length, begun, self.seconds + left - begun);
        }
        self.gesture = Some(gesture);
        gesture.at(self.seconds)
    }
}

/// Fester Bruchteil `[0, 1)` je Bewohner.
fn share(agent: AgentId, what: u64) -> f64 {
    splitmix64((u64::from(agent.raw()) ^ SALT).wrapping_add(what << 32)) as f64 / 2_f64.powi(64)
}

/// Der nächste Stand eines Bewohners; `last` fehlt, wenn er gerade erst erscheint. Dann ist
/// er so weit, wie er es mit dieser Stufe von Anfang an wäre. Was zu sehen ist, steht in
/// [`State::play`].
pub fn advance(
    last: Option<&State>,
    now: &Now,
    agent: AgentId,
    action: Option<&VisualAction>,
    lengths: &Lengths,
) -> State {
    let last = last.filter(|_| !now.held);
    if let Some(last) = last.filter(|_| now.paused) {
        let play = last.play.map(|p| Play { fixed: true, ..p });
        return State { play, ..*last };
    }
    let Some(action) = action else {
        return State::default();
    };
    let started_at = Some(action.started_at);
    // Die Szene liegt bis zu einen Tick hinter der Simulation.
    let start = action.started_at.ticks() as f64;
    let t = now.t.max(start);
    let real = |ticks: f64| rate(now).map_or(0.0, |rate| ticks / rate);
    let mut state = match last {
        Some(last) if last.started_at == started_at => *last,
        Some(_) => State::default(),
        None => State {
            seconds: real(t - start),
            ..State::default()
        },
    };
    if state.started_at == started_at && !now.is_still() {
        state.seconds += f64::from(now.seconds);
    }
    state.started_at = started_at;

    let shown = |clip, seconds: f64| Play {
        clip,
        seconds: seconds as f32,
        fixed: now.paused || now.held || now.is_still(),
    };
    let seconds = state.seconds;
    let rest = |clip: Clip| {
        let length = lengths.of(clip)?;
        // Versetzt, sonst bewegten sich Wartende im Takt.
        let cycle = seconds / length + share(agent, 0);
        Some(shown(clip, cycle.rem_euclid(1.0) * length))
    };
    state.play = match motion(action) {
        Motion::Seat | Motion::Stand => None,
        Motion::Loop(clip) => rest(clip),
        Motion::Wait if share(agent, 1) < 0.5 => rest(Clip::FoldArms),
        Motion::Wait => rest(Clip::Phone),
        Motion::Gesture(clip, between) => {
            let left = real((action.ends_at.ticks() as f64 - t).max(0.0));
            let length = lengths.of(clip);
            match length.and_then(|length| state.gesture(agent, length, left, now)) {
                Some(seconds) => Some(shown(clip, seconds)),
                None => between.and_then(rest),
            }
        }
    };
    state
}

#[cfg(test)]
mod tests;
