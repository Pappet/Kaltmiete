//! Ablauf und Bepunktung des Kassierens (Issue #169, Notiz 0061), ohne Bevy und ohne Zustand
//! der Simulation: scannen, Betrag nennen, Wechselgeld herausgeben.
//!
//! Hier entsteht nur die Qualität. Gebucht wird in der Simulation, und zwar immer der Preis:
//! Falsches Wechselgeld bewegt kein Geld.

use city_core::Money;
use city_sim::player::{TIMEOUT_QUALITY, limit_ticks};

/// Münzen und Scheine in Cent, vom kleinsten an.
pub const PIECES: [i64; 12] = [1, 2, 5, 10, 20, 50, 100, 200, 500, 1_000, 2_000, 5_000];
/// Zu Beginn gewählt: 1 €, in der Mitte. So ist kein Stück weit.
const FIRST_PICK: usize = 6;
/// So viele Stück Wechselgeld braucht ein Kunde höchstens; danach richtet sich, womit er
/// bezahlt.
pub const MOST_CHANGE: usize = 3;
/// Auf diese Beträge (Cent) rundet, wer nicht passend zahlt.
const ROUND_TO: [i64; 6] = [50, 100, 500, 1_000, 2_000, 5_000];

/// Schlechteste Qualität in Promille. Wer die Zeit verstreichen lässt, bekommt dieselbe:
/// Selbst abzuschließen ist nie schlechter.
const WORST: u16 = TIMEOUT_QUALITY;
/// Abzug für falsches Wechselgeld, bis [`SMALL_ERROR`] und darüber.
const WRONG_CHANGE: [u16; 2] = [200, 400];
const SMALL_ERROR: Money = Money(100);

/// Ein Posten auf dem Band. Gleiche Stücke zieht er zusammen über den Scanner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub name: String,
    pub price: Money,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// So viele Posten sind gescannt.
    Scan(usize),
    /// Alles gescannt, der Betrag ist noch nicht genannt.
    Total,
    /// Das Geld liegt da.
    Change,
    /// Herausgegeben oder abgegeben.
    Done,
}

/// Was eine Taste bedeutet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// Weiter: scannen, Betrag nennen, herausgeben.
    Next,
    Smaller,
    Larger,
    /// Ein Stück der gewählten Sorte dazulegen.
    Put,
    /// Eins davon zurücknehmen.
    Take,
}

/// Ein Kunde an der Kasse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sale {
    pub lines: Vec<Line>,
    pub total: Money,
    pub given: Money,
    pub step: Step,
    /// Gewählte Sorte in [`PIECES`].
    pub pick: usize,
    /// Hingelegte Stücke je Sorte.
    tray: [u32; PIECES.len()],
}

impl Sale {
    /// `seed` bestimmt, womit bezahlt wird; derselbe gibt immer dasselbe.
    pub fn new(lines: Vec<Line>, seed: u64) -> Self {
        let total = lines.iter().map(|l| l.price).sum();
        Self {
            lines,
            total,
            given: given(total, seed),
            step: Step::Scan(0),
            pick: FIRST_PICK,
            tray: [0; PIECES.len()],
        }
    }

    /// Hingelegtes Wechselgeld.
    pub fn laid(&self) -> Money {
        let pieces = self.tray.iter().zip(PIECES);
        Money(pieces.map(|(&n, cents)| i64::from(n) * cents).sum())
    }

    /// Hingelegt minus richtig: über null ist zu viel.
    pub fn error(&self) -> Money {
        self.laid() - (self.given - self.total)
    }

    /// `true`: Damit ist er fertig.
    pub fn press(&mut self, press: Press) -> bool {
        match (self.step, press) {
            (Step::Scan(done), Press::Next) if done + 1 < self.lines.len() => {
                self.step = Step::Scan(done + 1);
            }
            (Step::Scan(_), Press::Next) => self.step = Step::Total,
            (Step::Total, Press::Next) => self.step = Step::Change,
            (Step::Change, Press::Next) => {
                self.step = Step::Done;
                return true;
            }
            (Step::Change, Press::Smaller) => self.pick = self.pick.saturating_sub(1),
            (Step::Change, Press::Larger) => self.pick = (self.pick + 1).min(PIECES.len() - 1),
            (Step::Change, Press::Put) => {
                let laid = &mut self.tray[self.pick];
                *laid = (*laid + 1).min(99);
            }
            (Step::Change, Press::Take) => {
                let laid = &mut self.tray[self.pick];
                *laid = laid.saturating_sub(1);
            }
            (Step::Scan(_) | Step::Total | Step::Done, _) => {}
        }
        false
    }
}

/// Wechselgeld in möglichst wenigen Stücken: ihre Sorten, die größte zuerst.
pub fn change_pieces(change: Money) -> Vec<usize> {
    let mut left = change.cents().max(0);
    let mut pieces = Vec::new();
    for (i, cents) in PIECES.into_iter().enumerate().rev() {
        while left >= cents {
            pieces.push(i);
            left -= cents;
        }
    }
    pieces
}

/// Womit ein Kunde `total` bezahlen könnte: passend oder aufgerundet, wenn dabei höchstens
/// [`MOST_CHANGE`] Stück zurückkommen.
fn payments(total: Money) -> Vec<Money> {
    let round = |to: i64| Money((total.cents() + to - 1) / to * to);
    let mut all = vec![total];
    all.extend(ROUND_TO.map(round));
    all.retain(|&given| change_pieces(given - total).len() <= MOST_CHANGE);
    all.sort();
    all.dedup();
    all
}

fn given(total: Money, seed: u64) -> Money {
    let all = payments(total);
    // SplitMix64: Kunde und Beginn liegen nah beieinander, die Wahl soll es nicht.
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    all[((z ^ (z >> 31)) % all.len() as u64) as usize]
}

/// Qualität in Promille. `error` ist [`Sale::error`], `elapsed` die Ticks seit dem Beginn,
/// `longest` die Höchstdauer des Vertrags. Zeit darüber kostet linear bis zur Hälfte.
pub fn quality(error: Money, elapsed: u64, longest: u64) -> u16 {
    let wrong = match error.cents().abs() {
        0 => 0,
        e if e <= SMALL_ERROR.cents() => WRONG_CHANGE[0],
        _ => WRONG_CHANGE[1],
    };
    let spare = limit_ticks(longest).saturating_sub(longest).max(1);
    let over = elapsed.saturating_sub(longest).min(spare);
    let late = (u64::from(1_000 - WORST) * over).div_ceil(spare) as u16;
    1_000_u16.saturating_sub(wrong + late).max(WORST)
}

#[cfg(test)]
mod tests;
