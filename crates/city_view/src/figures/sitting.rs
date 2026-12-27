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
//! - **Ohne Tätigkeit,** also nach dem Ende oder einem Abbruch, bleibt sie bei 1× erst, wie sie
//!   war: [`HOLD`] lang und solange der Körper noch aus dem Möbel kommt. Geht sie dann los,
//!   blendet sie von dort ins Gehen, sonst ins Stehen. Stünde sie dazwischen schon, müsste das
//!   Gehen warten ([`super::pose`]), und sie rutschte mit stillen Beinen los.
//! - **Folgt gleich die nächste,** geht es weiter, wo sie abbrach. Wer schon aufstand, setzt
//!   sich neu.

use city_core::{SimTime, TimeScale};

use super::acts;
use super::pose::{BLEND_SECONDS, Lengths, Now};
use crate::glide::HOLD_TICKS;

/// So lange (Echtsekunden) muss jemand zwischen Hinsetzen und Aufstehen sitzen können, sonst
/// gibt es beides nicht.
const SEATED_SECONDS: f64 = 1.0;
/// So lange (Ticks) bleibt ohne Tätigkeit, wie er war, wer gleich losgehen könnte. In LOD 2
/// geht es erst nach [`HOLD_TICKS`] los, der eine Tick mehr ist Luft.
const HOLD: f64 = HOLD_TICKS + 1.0;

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
    /// Seit wann keine Tätigkeit mehr da ist (Ticks).
    gone_since: Option<f64>,
}

/// Der nächste Stand. `last` fehlt, wenn er noch nicht am Platz war, und `appears` sagt, dass
/// man ihn im letzten Bild gar nicht kannte. `times` sind `started_at` und `ends_at` der
/// Tätigkeit am Platz. `leaves` sagt, dass der Körper gerade aus dem Möbel kommt, während die
/// Figur noch am Platz steht.
pub fn advance(
    last: Option<&State>,
    appears: bool,
    now: &Now,
    times: Option<(SimTime, SimTime)>,
    leaves: bool,
    lengths: &Lengths,
) -> State {
    let last = last.filter(|_| !now.held);
    if let Some(last) = last.filter(|_| now.paused) {
        return *last;
    }
    let smooth = now.held || now.scale == TimeScale::X1;
    let gone_since = last.and_then(|l| l.gone_since);
    let just_gone = gone_since.is_none_or(|since| now.t < since + HOLD);
    let Some((started_at, ends_at)) = times else {
        let shown = match last.map(|l| l.shown) {
            Some(shown) if smooth && (just_gone || leaves) => shown,
            // Ohne Überblenden wäre alles andere ein Zucken.
            None => sits_if(!smooth),
            Some(shown) => sits_if(!smooth && shown.stage <= Stage::Seated),
        };
        return State {
            shown,
            started_at: None,
            begun: now.t,
            gone_since: gone_since.or(Some(now.t)),
        };
    };
    let same = last.filter(|l| l.started_at == Some(started_at));
    // Die vorige brach eben erst ab.
    let resumed = last.filter(|_| gone_since.is_some() && just_gone);
    let resumed = resumed.map(|l| l.shown);
    let begun = match (same, resumed) {
        (Some(last), _) => last.begun,
        (None, _) if appears || now.held => started_at.ticks() as f64,
        (None, Some(shown)) if shown.stage == Stage::Down => {
            now.t - acts::rate(now).map_or(0.0, |rate| rate * f64::from(shown.seconds))
        }
        (None, _) => now.t,
    };
    let resumed = resumed.filter(|shown| shown.stage == Stage::Seated);
    let before = same.map(|l| l.shown).or(resumed).map(|shown| shown.stage);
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
        gone_since: None,
    }
}

fn sits_if(seated: bool) -> Shown {
    match seated {
        true => Stage::Seated.into(),
        false => Stage::Risen.into(),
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
