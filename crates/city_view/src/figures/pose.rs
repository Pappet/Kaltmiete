//! Welche Clips eine Figur gerade zeigt, mit Zeit und Gewicht.
//!
//! Bevys eigene Uhr kennt weder unsere Pause noch das Tempo und wäre in Aufnahmen nicht
//! wiederholbar. Deshalb rechnet [`advance`] je Bild und Bewohner die Zeit im Clip selbst
//! aus: aus der Szene, dem Takt und dem Stand des letzten Bilds, ohne Bevy-App.
//!
//! | Stufe | Verhalten |
//! | --- | --- |
//! | Pause | alles steht, auch das Atmen und eine halbe Überblendung |
//! | 1× | Schritte passen zum Weg, Wechsel blenden in [`BLEND_SECONDS`] über |
//! | 5× | höchstens [`MAX_CYCLES_PER_S`], die Füße rutschen; Wechsel ohne Überblenden |
//! | ab 20× | feste Posen |
//! | Aufnahme | nur aus Tick, ID und Strecke; was vorher war und die Stufe zählen nicht |
//!
//! - **Gehen:** Die Phase wächst mit dem waagerechten Weg, den man im Bild sieht, geteilt
//!   durch die Schrittlänge. `AgentVisual::walked` taugt dafür nur in Aufnahmen: Es
//!   beginnt auf jedem Weg neu bei 0 und kennt das Gleiten nicht ([`crate::glide`]). Sie
//!   zählt in Durchläufen, damit Gehen und Laufen dieselbe haben.
//! - **Laufen:** ab [`JOG_FROM`], zurück unter [`WALK_BELOW`]. Es zählt das Tempo, das der
//!   Bewohner bei 1× hätte, sonst liefen bei 5× alle. Aufnahmen kennen kein Tempo und
//!   zeigen immer Gehen.
//! - **Kurze Halte bei 5×:** Wer im Regal zugreift, ist kaum angekommen, da geht es schon
//!   weiter. Dafür stellt er sich nicht hin ([`STOP_SECONDS`]).
//! - **Sprünge** (Laden, Stockwerk, wer zu weit weg ist zum Gleiten) sind kein Weg.
//! - **Reihenfolge:** Gehen und Gleiten, dann die Tätigkeit ([`super::acts`]), dann Sitzen,
//!   Liegen und Dusche am Platz ([`super::seats`]), sonst Stehen.
//! - **Tätigkeiten** bringen Clip und Zeit mit. Blendet einer aus, bleibt er stehen, wo er
//!   zuletzt war. Beginnt derselbe dabei neu, wartet er, bis der alte ganz ausgeblendet ist.
//!
//! Vorläufig, Frage an Peter: wie sich Figuren im Zeitraffer bewegen und ab welchem Tempo
//! sie laufen.

use bevy::prelude::*;
use city_core::hash::splitmix64;
use city_core::{AgentId, TimeScale};

use super::acts;
use super::read::Measures;
use super::seats::{Spot, Stance};
use crate::bridge::X1_TICKS;
use crate::glide::reach;

/// Dauer einer Überblendung bei 1× (Echtsekunden).
pub const BLEND_SECONDS: f32 = 0.2;
/// Schneller bewegt niemand die Beine (Durchläufe je Echtsekunde). Beim Gehen ist das
/// viermal so schnell wie der Clip.
const MAX_CYCLES_PER_S: f64 = 3.0;
/// Ab hier läuft, wer bisher ging (m/s bei 1×, auf der Treppe entlang der Schräge).
const JOG_FROM: f64 = 2.4;
/// Darunter geht, wer bisher lief.
const WALK_BELOW: f64 = 2.2;
/// Wer am Platz nur so weit rückt (Meter), macht dafür keinen Schritt.
const SHORT_GLIDE: f32 = 0.4;
/// So lange (Echtsekunden) hält bei 5× mitten im Schritt inne, wer stehen bleibt. Erst
/// danach steht er. Wer 10 bis 20 s Spielzeit ins Regal greift, steht nach dem Gleiten nur
/// noch bis zu 0,035 s; ohne Überblenden wäre das ein Zucken.
const STOP_SECONDS: f32 = 0.05;
/// Phase der festen Gehpose: Am Anfang des Clips stehen die Beine am weitesten
/// auseinander.
const STILL_CYCLE: f64 = 0.0;
/// Trennt den Versatz je Bewohner von anderen Zahlen aus demselben Mischer.
const SALT: u64 = 0x706F_7365_0000_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clip {
    Idle,
    Walk,
    Jog,
    Sit,
    Lie,
    /// Zu einer Tätigkeit. Fehlt in Figuren von einem älteren Bau.
    Act(acts::Clip),
}

impl Clip {
    /// Alle, die eine Datei haben muss.
    pub const ALWAYS: [Self; 5] = [Self::Idle, Self::Walk, Self::Jog, Self::Sit, Self::Lie];

    /// Name in der Datei ([`super::read::CLIPS`]).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Idle => "Idle_Loop",
            Self::Walk => "Walk_Loop",
            Self::Jog => "Jog_Fwd_Loop",
            Self::Sit => "Sitting_Idle_Loop",
            Self::Lie => "LayToIdle",
            Self::Act(act) => act.name(),
        }
    }

    fn moves(self) -> bool {
        matches!(self, Self::Walk | Self::Jog)
    }
}

/// Ein Clip an der Stelle `seconds`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Play {
    pub clip: Clip,
    pub seconds: f32,
    pub weight: f32,
}

/// Was die Figur in diesem Bild zeigt. Die Gewichte ergeben zusammen 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub play: Play,
    /// Der vorige Clip, solange er noch ausblendet.
    pub fading: Option<Play>,
    /// So weit steht die Figur über dem Boden (Meter): Bett und Wanne.
    pub lift: f32,
    /// Die Pose bleibt gleich, bis sich am Bewohner oder am Takt etwas ändert. Wer sie
    /// einmal gesetzt hat, muss die Clips nicht weiter auswerten, solange [`advance`]
    /// dieselbe liefert.
    pub fixed: bool,
}

/// Der Takt in diesem Bild.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    /// Zeit der Szene in Ticks ([`city_scene::scene_time`]).
    pub t: f64,
    /// Echtsekunden seit dem letzten Bild.
    pub seconds: f32,
    pub scale: TimeScale,
    /// Ticks je Echtsekunde bei 1×.
    pub x1: u32,
    pub paused: bool,
    /// Aufnahme.
    pub held: bool,
}

impl Now {
    /// Ab 20× bewegen sich die Glieder nicht mehr.
    pub fn is_still(&self) -> bool {
        match self.scale {
            TimeScale::X1 | TimeScale::X5 => false,
            TimeScale::X20 | TimeScale::X120 | TimeScale::Headless => true,
        }
    }
}

/// Ein Bewohner in diesem Bild.
#[derive(Clone, Copy, Debug)]
pub struct Resident<'a> {
    pub agent: AgentId,
    /// Fußpunkt, wie man ihn sieht, also nach dem Gleiten.
    pub position: Vec3,
    /// `AgentVisual::walked`
    pub walked: Option<f32>,
    /// Waagerechte Länge des Übergangs, in dem er gerade gleitet (Meter). Zählt in
    /// Aufnahmen nicht, dort gleitet niemand.
    pub glide: Option<f32>,
    pub spot: Option<&'a Spot>,
    /// Was seine Tätigkeit zeigt. Zählt nur, solange er [`rests`](Self::rests).
    pub act: Option<acts::Play>,
}

impl Resident<'_> {
    /// Steht er still, wo er hingehört? Vorher sitzt, liegt und tut er nichts.
    pub fn rests(&self) -> bool {
        self.walked.is_none() && self.glide.is_none()
    }
}

/// Kennwerte der Clips eines Geschlechts, Längen in Metern und Sekunden.
#[derive(Clone, Copy, Debug)]
pub struct Lengths {
    pub walk_stride: f32,
    pub jog_stride: f32,
    pub walk: f32,
    pub jog: f32,
    pub idle: f32,
    pub sit: f32,
}

impl From<&Measures> for Lengths {
    /// Dass alle Werte da und größer als 0 sind, prüft der Leser.
    fn from(m: &Measures) -> Self {
        Self {
            walk_stride: m.stride_m[Clip::Walk.name()],
            jog_stride: m.stride_m[Clip::Jog.name()],
            walk: m.clip_s[Clip::Walk.name()],
            jog: m.clip_s[Clip::Jog.name()],
            idle: m.clip_s[Clip::Idle.name()],
            sit: m.clip_s[Clip::Sit.name()],
        }
    }
}

impl Lengths {
    fn stride(&self, gait: Clip) -> f64 {
        f64::from(match gait {
            Clip::Jog => self.jog_stride,
            _ => self.walk_stride,
        })
    }
}

/// Höhe über dem Boden, die sich in [`BLEND_SECONDS`] einstellt.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lift {
    now: f32,
    goal: f32,
    /// Echtsekunden bis dahin.
    left: f32,
}

impl Lift {
    fn at(height: f32) -> Self {
        Self {
            now: height,
            goal: height,
            left: 0.0,
        }
    }

    fn toward(mut self, goal: f32, seconds: f32) -> Self {
        if goal != self.goal {
            (self.goal, self.left) = (goal, BLEND_SECONDS);
        }
        if self.left <= seconds {
            return Self::at(goal);
        }
        self.now += (goal - self.now) * seconds / self.left;
        self.left -= seconds;
        self
    }
}

/// Stand eines Bewohners von Bild zu Bild. Wer aus der Szene fällt, verliert ihn.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub pose: Pose,
    agent: AgentId,
    t: f64,
    position: Vec3,
    walked: Option<f32>,
    /// Gehen oder Laufen.
    gait: Clip,
    clip: Clip,
    fading: Option<Clip>,
    /// Gewicht von `clip`.
    weight: f32,
    /// Phase der Beine in Durchläufen, `[0, 1)`.
    cycle: f64,
    /// Uhr für Stehen und Sitzen (Echtsekunden).
    seconds: f64,
    /// So lange bewegt er sich schon nicht mehr (Echtsekunden).
    stopped: f32,
    /// Letzte Stelle in jedem Clip zu einer Tätigkeit, nach [`acts::Clip::ALL`].
    acts: [f32; acts::Clip::ALL.len()],
    lift: Lift,
}

impl State {
    /// Ohne Vorgeschichte.
    fn new(now: &Now, who: &Resident, lengths: &Lengths) -> Self {
        let gait = Clip::Walk;
        let clip = wanted(who, gait);
        let way = f64::from(who.walked.unwrap_or(0.0));
        let play = Play {
            clip,
            seconds: 0.0,
            weight: 1.0,
        };
        Self {
            pose: Pose {
                play,
                fading: None,
                lift: 0.0,
                fixed: false,
            },
            agent: who.agent,
            t: now.t,
            position: who.position,
            walked: who.walked,
            gait,
            clip,
            fading: None,
            weight: 1.0,
            cycle: (way / lengths.stride(gait)).rem_euclid(1.0),
            seconds: 0.0,
            stopped: 0.0,
            acts: Default::default(),
            lift: Lift::at(height(who, clip)),
        }
        .acting(who, now)
    }

    /// Merkt sich die Stelle im Clip der Tätigkeit. Die anderen bleiben, wo sie waren, und
    /// auch er, solange er noch ausblendet.
    fn acting(mut self, who: &Resident, now: &Now) -> Self {
        let fades = |clip| now.scale == TimeScale::X1 && self.fading == Some(Clip::Act(clip));
        if let Some(act) = who.act.filter(|act| !fades(act.clip)) {
            self.acts[act.clip as usize] = act.seconds;
        }
        self
    }

    /// Blendet in Richtung `want`. Mehr als zwei Clips gibt es nie: Wer mittendrin umkehrt,
    /// blendet zurück, ein dritter Clip wartet, bis der zweite ganz da ist. Auch eine
    /// Tätigkeit wartet, wenn ihr Clip noch ausblendet: Sie beginnt an einer anderen Stelle.
    fn blend(&mut self, want: Clip, seconds: f32) {
        if want != self.clip {
            match self.fading {
                None => {
                    (self.fading, self.weight) = (Some(self.clip), 0.0);
                    self.clip = want;
                }
                Some(old) if old == want && !matches!(want, Clip::Act(_)) => {
                    (self.fading, self.weight) = (Some(self.clip), 1.0 - self.weight);
                    self.clip = want;
                }
                Some(_) => {}
            }
        }
        self.weight += seconds / BLEND_SECONDS;
        if self.weight >= 1.0 {
            (self.fading, self.weight) = (None, 1.0);
        }
    }

    /// Setzt die Pose aus dem Stand zusammen.
    fn finish(mut self, lengths: &Lengths, frozen: bool) -> Self {
        let play = |clip, weight| Play {
            clip,
            seconds: self.seek(clip, lengths),
            weight,
        };
        let fading = self.fading.map(|old| play(old, 1.0 - self.weight));
        let at_rest = self.clip == Clip::Lie && fading.is_none() && self.lift.left == 0.0;
        self.pose = Pose {
            play: play(self.clip, self.weight),
            fading,
            lift: self.lift.now,
            fixed: frozen || at_rest,
        };
        self
    }

    /// Stelle im Clip. Stehende und Sitzende sind je Bewohner versetzt, sonst atmeten alle
    /// im Takt.
    fn seek(&self, clip: Clip, lengths: &Lengths) -> f32 {
        let offset = splitmix64(u64::from(self.agent.raw()) ^ SALT) as f64 / 2_f64.powi(64);
        let (cycle, length) = match clip {
            Clip::Walk => (self.cycle, lengths.walk),
            Clip::Jog => (self.cycle, lengths.jog),
            Clip::Idle => (
                self.seconds / f64::from(lengths.idle) + offset,
                lengths.idle,
            ),
            Clip::Sit => (self.seconds / f64::from(lengths.sit) + offset, lengths.sit),
            // Nur das erste Bild: Danach steht der Clip auf.
            Clip::Lie => return 0.0,
            Clip::Act(act) => return self.acts[act as usize],
        };
        cycle.rem_euclid(1.0) as f32 * length
    }
}

/// Der Clip zu dem, was der Bewohner tut. `gait` gilt, wenn er sich bewegt.
fn wanted(who: &Resident, gait: Clip) -> Clip {
    if who.walked.is_some() || who.glide.is_some_and(|way| way >= SHORT_GLIDE) {
        return gait;
    }
    if !who.rests() {
        return Clip::Idle;
    }
    if let Some(act) = who.act {
        return Clip::Act(act.clip);
    }
    match who.spot.map(Spot::stance) {
        Some(Stance::Sit) => Clip::Sit,
        Some(Stance::Lie) => Clip::Lie,
        Some(Stance::Stand) | None => Clip::Idle,
    }
}

/// Höhe über dem Boden zu `clip`; auf den Platz steigt erst, wer nicht mehr geht.
fn height(who: &Resident, clip: Clip) -> f32 {
    match who.spot {
        Some(spot) if who.glide.is_none() && !clip.moves() => spot.height(),
        _ => 0.0,
    }
}

/// Tempo seit dem letzten Bild in m/s bei 1×. `None` ohne Weg, am Anfang eines neuen Wegs
/// (`walked` springt zurück) und wenn mehr dazwischenliegt, als jemand gehen kann.
fn speed(last: &State, now: &Now, who: &Resident) -> Option<f64> {
    let ticks = now.t - last.t;
    let flat = who.walked? - last.walked?;
    let up = match who.glide {
        None => who.position.y - last.position.y,
        Some(_) => 0.0,
    };
    let way = flat.hypot(up);
    (ticks > 0.0 && flat > 0.0 && way <= reach(ticks))
        .then(|| f64::from(way) / ticks * f64::from(now.x1))
}

/// Der nächste Stand eines Bewohners; `last` fehlt, wenn er gerade erst erscheint. Die Pose
/// steht in [`State::pose`].
pub fn advance(last: Option<&State>, now: &Now, who: &Resident, lengths: &Lengths) -> State {
    if now.held {
        let who = Resident {
            glide: None,
            ..*who
        };
        let mut state = State::new(now, &who, lengths);
        // Nicht `x1`: Aufnahmen hängen nicht am Vergleichstempo.
        state.seconds = now.t / f64::from(X1_TICKS);
        return state.finish(lengths, true);
    }
    let Some(last) = last else {
        let mut state = State::new(now, who, lengths);
        if now.is_still() {
            state.cycle = STILL_CYCLE;
        }
        return state.finish(lengths, now.paused || now.is_still());
    };
    let mut state = last.clone();
    if now.paused {
        state.pose.fixed = true;
        return state;
    }
    state = state.acting(who, now);

    let stops = wanted(who, last.gait) == Clip::Idle;
    let pauses = stops
        && now.scale == TimeScale::X5
        && last.clip.moves()
        && who.spot.is_none()
        && last.stopped < STOP_SECONDS;
    state.stopped = if stops {
        last.stopped + now.seconds
    } else {
        0.0
    };
    state.gait = match (speed(last, now, who), last.gait) {
        // Es gibt nur eine feste Gehpose.
        _ if now.is_still() => Clip::Walk,
        (_, gait) if pauses => gait,
        (Some(v), Clip::Jog) if v < WALK_BELOW => Clip::Walk,
        (Some(v), Clip::Walk) if v >= JOG_FROM => Clip::Jog,
        (None, _) if who.walked.is_none() && who.glide.is_none() => Clip::Walk,
        (_, gait) => gait,
    };
    let want = match pauses {
        true => state.gait,
        false => wanted(who, state.gait),
    };

    if now.is_still() {
        // Die Uhr bleibt stehen, damit nach dem Zeitraffer niemand zuckt.
        state.cycle = STILL_CYCLE;
    } else {
        state.seconds += f64::from(now.seconds);
        let step = who.position - last.position;
        let walks = who.glide.is_some() || step.length() <= reach((now.t - last.t).max(0.0));
        if want.moves() && walks && !pauses {
            let cycles = f64::from(step.xz().length()) / lengths.stride(state.gait);
            let most = MAX_CYCLES_PER_S * f64::from(now.seconds);
            state.cycle = (state.cycle + cycles.min(most)).rem_euclid(1.0);
        }
    }

    if now.scale == TimeScale::X1 {
        state.blend(want, now.seconds);
        // Solange der Clip noch wartet, bleibt auch die Höhe.
        let goal = match state.clip == want {
            true => height(who, want),
            false => state.lift.goal,
        };
        state.lift = state.lift.toward(goal, now.seconds);
    } else {
        (state.clip, state.fading, state.weight) = (want, None, 1.0);
        state.lift = Lift::at(height(who, want));
    }
    (state.t, state.position, state.walked) = (now.t, who.position, who.walked);
    state.finish(lengths, now.is_still())
}

#[cfg(test)]
mod tests;
