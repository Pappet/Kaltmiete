//! Hinsetzen, Sitzen und Aufstehen an einem Platz zum Sitzen ([`super::seats`]).
//!
//! Bei 1× setzt sich die Figur, sobald sie am Platz steht, und ist genau zu `ends_at` wieder
//! auf den Beinen: Danach geht der Körper sofort los. [`advance`] sagt je Bild, wie weit sie
//! ist, [`super::pose`] macht daraus Clips.
//!
//! | Stufe | Verhalten |
//! | --- | --- |
//! | Pause | alles steht |
//! | 1× | [`Stage::Down`], [`Stage::Seated`], [`Stage::Up`] |
//! | ab 5× | sitzt sofort und bis zum Schluss; wer schon aufsteht, steht |
//! | Aufnahme | wie 1×, nur aus Tick, `started_at` und `ends_at` |
//!
//! - **Beginn:** Der Körper kommt in LOD 0 manchmal erst am Platz an, wenn die Tätigkeit
//!   schon läuft, an der Toilette bis zu 2 s später. Sie setzt sich trotzdem ganz hin, denn
//!   die Uhr beginnt mit der Ankunft. Aufnahmen und wer mittendrin in die Szene kommt,
//!   kennen die nicht und rechnen ab `started_at`.
//! - **Nie zurück:** Wer sitzt, setzt sich beim Wechsel auf 1× nicht noch einmal, und wer
//!   aufsteht, setzt sich beim Wechsel auf 5× nicht wieder.
//! - **Zu kurz** für beide Clips und [`SEATED_SECONDS`] dazwischen: nur überblenden, am Ende
//!   so früh, dass sie zu `ends_at` steht.
//! - **Abbruch:** Ohne Tätigkeit steht sie. Bei 1× blendet das über, egal wie weit sie war.

use city_core::{SimTime, TimeScale};

use super::acts;
use super::pose::{BLEND_SECONDS, Lengths, Now};

/// So lange (Echtsekunden) muss jemand zwischen Hinsetzen und Aufstehen sitzen können, sonst
/// gibt es beides nicht.
const SEATED_SECONDS: f64 = 1.0;

/// Wie weit jemand ist, der Reihe nach.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Down,
    Seated,
    Up,
    /// Wieder auf den Beinen, noch am Platz.
    Risen,
}

/// Was am Platz zu sehen ist.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub stage: Stage,
    /// Stelle im Clip beim Hinsetzen und Aufstehen.
    pub seconds: f32,
}

impl From<Stage> for Shown {
    fn from(stage: Stage) -> Self {
        Self {
            stage,
            seconds: 0.0,
        }
    }
}

/// Stand eines Bewohners von Bild zu Bild, solange er an einem Platz zum Sitzen ist.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub shown: Shown,
    /// Die Tätigkeit; `None` ohne.
    started_at: Option<SimTime>,
    /// Zeit der Szene, zu der er sie begann (Ticks).
    begun: f64,
}

/// Der nächste Stand. `last` fehlt, wenn er noch nicht am Platz war, und `appears` sagt, dass
/// man ihn im letzten Bild gar nicht kannte. `times` sind `started_at` und `ends_at` der
/// Tätigkeit am Platz.
pub fn advance(
    last: Option<&State>,
    appears: bool,
    now: &Now,
    times: Option<(SimTime, SimTime)>,
    lengths: &Lengths,
) -> State {
    let last = last.filter(|_| !now.held);
    if let Some(last) = last.filter(|_| now.paused) {
        return *last;
    }
    let before = last.map(|l| l.shown.stage);
    let smooth = now.held || now.scale == TimeScale::X1;
    let Some((started_at, ends_at)) = times else {
        let stage = match before {
            // Zwischen zwei Aufgaben fehlt die Tätigkeit kurz. Ohne Überblenden wäre das ein
            // Zucken.
            None | Some(Stage::Down | Stage::Seated) if !smooth => Stage::Seated,
            _ => Stage::Risen,
        };
        return State {
            shown: stage.into(),
            started_at: None,
            begun: now.t,
        };
    };
    let same = last.filter(|l| l.started_at == Some(started_at));
    let begun = match same {
        Some(last) => last.begun,
        None if appears || now.held => started_at.ticks() as f64,
        None => now.t,
    };
    let before = same.map(|l| l.shown.stage);
    let shown = match smooth {
        true => {
            let shown = by_time(begun, ends_at, now, lengths);
            let done = before.filter(|before| *before > shown.stage);
            done.map_or(shown, Shown::from)
        }
        false => match before {
            Some(Stage::Up | Stage::Risen) => Stage::Risen.into(),
            Some(Stage::Down | Stage::Seated) | None => Stage::Seated.into(),
        },
    };
    State {
        shown,
        started_at: Some(started_at),
        begun,
    }
}

/// Wie weit er bei 1× ist, allein aus den Zeiten.
fn by_time(begun: f64, ends_at: SimTime, now: &Now, lengths: &Lengths) -> Shown {
    let real = |ticks: f64| acts::rate(now).map_or(0.0, |rate| ticks / rate);
    let ends = ends_at.ticks() as f64;
    let (since, left) = (
        real((now.t - begun).max(0.0)),
        real((ends - now.t).max(0.0)),
    );
    let (down, up) = (f64::from(lengths.sit_down), f64::from(lengths.stand_up));
    if real(ends - begun) < down + SEATED_SECONDS + up {
        return match left <= f64::from(BLEND_SECONDS) {
            true => Stage::Risen.into(),
            false => Stage::Seated.into(),
        };
    }
    let at = |stage, seconds: f64| Shown {
        stage,
        seconds: seconds as f32,
    };
    if since < down {
        at(Stage::Down, since)
    } else if left <= up {
        at(Stage::Up, up - left)
    } else {
        Stage::Seated.into()
    }
}

#[cfg(test)]
mod tests;
