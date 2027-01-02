//! Vermietung in der Ansicht (M5, Notiz 0098): die freien Wohnungen in seinem Haus, ihre
//! Bewerber und was er mit ihnen vorhat.
//!
//! `M` öffnet und schließt, Pfeil hoch und runter wählen. Eingabe inseriert eine Wohnung oder
//! sagt einem Bewerber zu, `Entf` sagt ab. Was endgültig ist, fragt der Kasten erst nach
//! ([`Ask`]), und darauf antwortet nur `J`: Zweimal Eingabe sagt niemandem zu.
//!
//! Wohnungen und Bewerber gehören der Simulation; Inserat und Antwort gehen als Wunsch an den
//! Takt ([`Clockwork::acts`]). Das Spiel läuft weiter. In der Pause lässt sich lesen und
//! vergleichen, senden erst danach.
//!
//! Der Kasten liegt am Platz des Postfachs und des Kastens zum Warten; es ist höchstens einer
//! davon offen. Wer kassiert, hat keinen.
//!
//! In Aufnahmen ruhen die Tasten; die Serie drückt selbst ([`Lettings::press`]).

use bevy::app::RunFixedMainLoop;
use bevy::prelude::*;
use city_core::Intent;
use city_sim::SimWorld;
use city_sim::player::LettingError;

use crate::act::{self, NOTE_SECONDS, Note};
use crate::bridge::{BridgeSet, Clockwork, Sim};
use crate::camera::{ViewWindow, unfocused};
use crate::lapse::{self, Resting};
use crate::letting_text::{Book, Pick};
use crate::player::{self, ViewMode, first_person, toggle};
use crate::post::{self, PAUSED, Post, Repeat};
use crate::post_text;
use crate::till::Desk;

const KEY: KeyCode = KeyCode::KeyM;
const ENTER: [KeyCode; 2] = [KeyCode::Enter, KeyCode::NumpadEnter];
/// Kleine Tastaturen haben kein `Entf`.
const REFUSE: [KeyCode; 2] = [KeyCode::Delete, KeyCode::Backspace];
const YES: KeyCode = KeyCode::KeyJ;
/// Antwort auf `M`, solange ihm kein Haus gehört.
pub const NO_HOUSE: &str = "Du hast kein Haus zum Vermieten";

/// Was sich nicht zurücknehmen lässt und worauf der Kasten ein Ja verlangt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Diesem Bewerber zusagen.
    Promise(u32),
    Refuse(u32),
    /// Inserat dieser Wohnung zurückziehen, obwohl Bewerber warten.
    Withdraw(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Up,
    Down,
    Enter,
    Refuse,
    Yes,
}

/// Stand des Kastens, nie gespeichert.
#[derive(Resource, Clone, Debug, Default)]
pub struct Lettings {
    pub open: bool,
    pick: Option<Pick>,
    /// Zeile der Wahl. Verschwindet sie, gilt, was dorthin nachrückt.
    row: usize,
    ask: Option<Ask>,
    repeat: Repeat,
}

/// Gehört ihm ein Haus, und gibt es ihn noch?
pub fn lets(sim: &SimWorld) -> bool {
    sim.player().is_some() && sim.player_house().is_some()
}

impl Lettings {
    /// Was im Kasten steht.
    pub fn book(&self, sim: &SimWorld) -> Book {
        Book {
            now: sim.now(),
            flats: sim.player_flats(),
            applicants: sim.player_applicants(),
            pick: self.pick.clone(),
            ask: self.ask.clone(),
        }
    }

    /// Öffnet auf dem ersten wartenden Bewerber, sonst auf der ersten freien Wohnung.
    pub fn show(&mut self, sim: &SimWorld) {
        let book = self.book(sim);
        let waiting = book.applicants.iter().find(|a| a.moves_in_at.is_none());
        let first = waiting.map(|a| Pick::Applicant(a.number));
        let entries = book.entries();
        let row = entries.iter().position(|e| Some(e) == first.as_ref());
        *self = Self {
            open: true,
            ..Self::default()
        };
        self.choose(&entries, row.unwrap_or(0));
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    /// `Esc`: nimmt erst die Frage zurück, dann schließt es.
    pub fn back(&mut self) {
        if self.ask.take().is_none() {
            self.close();
        }
    }

    fn choose(&mut self, entries: &[Pick], row: usize) {
        (self.pick, self.row) = (entries.get(row).cloned(), row);
    }

    /// Hält die Wahl fest, während Bewerber kommen und gehen. Eine Frage verfällt mit dem, wonach
    /// sie fragt.
    pub fn follow(&mut self, sim: &SimWorld) {
        let book = self.book(sim);
        let entries = book.entries();
        let kept = entries.iter().position(|e| Some(e) == self.pick.as_ref());
        let last = entries.len().saturating_sub(1);
        self.choose(&entries, kept.unwrap_or(self.row.min(last)));
        self.ask.take_if(|ask| !book.still(ask));
    }

    /// Ein Tastendruck im offenen Kasten: der Wunsch, der daraus folgt, oder warum es keinen
    /// gibt. In der Pause (`paused`) bleibt alles, wie es ist.
    pub fn press(
        &mut self,
        press: Press,
        sim: &SimWorld,
        paused: bool,
    ) -> Option<Result<Intent, String>> {
        self.follow(sim);
        let book = self.book(sim);
        let send = |intent| match paused {
            true => Some(Err(PAUSED.to_owned())),
            false => Some(Ok(intent)),
        };
        if let Some(ask) = self.ask.clone() {
            // Alles außer Ja und den Pfeilen prallt ab, auch ein zweites Eingabe.
            match press {
                Press::Yes => {
                    if !paused {
                        self.ask = None;
                    }
                    return send(match ask {
                        Ask::Promise(applicant) => Intent::AnswerApplicant {
                            applicant,
                            accept: true,
                        },
                        Ask::Refuse(applicant) => Intent::AnswerApplicant {
                            applicant,
                            accept: false,
                        },
                        Ask::Withdraw(unit) => Intent::AdvertiseFlat { unit, on: false },
                    });
                }
                Press::Up | Press::Down => self.ask = None,
                Press::Enter | Press::Refuse => {}
            }
            return None;
        }
        match press {
            Press::Up | Press::Down => {
                let entries = book.entries();
                let row = match press {
                    Press::Up => self.row.saturating_sub(1),
                    _ => self.row + 1,
                };
                self.choose(&entries, row.min(entries.len().saturating_sub(1)));
            }
            Press::Enter => {
                if let Some(applicant) = book.answerable() {
                    if !applicant.can_pay {
                        let needed = applicant.due_at_move_in;
                        let why = LettingError::CannotPay { needed };
                        return Some(Err(post_text::letting::rejected(&why)));
                    }
                    self.ask = Some(Ask::Promise(applicant.number));
                } else if let Some((flat, on)) = book.listable() {
                    let unit = flat.unit.clone();
                    let waiting = flat.listing.as_ref().map_or(0, |l| l.waiting);
                    if on || waiting == 0 {
                        return send(Intent::AdvertiseFlat { unit, on });
                    }
                    self.ask = Some(Ask::Withdraw(unit));
                }
            }
            Press::Refuse => {
                self.ask = book.answerable().map(|a| Ask::Refuse(a.number));
            }
            Press::Yes => {}
        }
        None
    }
}

pub struct LettingPlugin;

impl Plugin for LettingPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Lettings>()
            .add_systems(
                RunFixedMainLoop,
                keys.run_if(first_person)
                    .after(toggle)
                    .after(act::keys)
                    // Danach: Öffnet sich im selben Bild ein anderer Kasten, weicht dieser.
                    .after(lapse::keys)
                    .after(post::keys)
                    .before(player::look)
                    .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
            )
            .add_systems(
                Update,
                settle.after(BridgeSet::Tick).before(BridgeSet::Scene),
            );
    }
}

/// `M`, Pfeil hoch und runter, Eingabe, `Entf` und `J`.
#[allow(clippy::too_many_arguments)]
pub fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    window: ViewWindow,
    time: Res<Time<Real>>,
    (sim, desk): (Res<Sim>, Res<Desk>),
    mut clock: ResMut<Clockwork>,
    (mut post, mut resting): (ResMut<Post>, ResMut<Resting>),
    mut lettings: ResMut<Lettings>,
    mut note: ResMut<Note>,
) {
    if clock.held || unfocused(&window) {
        return;
    }
    let sim = &sim.0;
    let opens = keys.just_pressed(KEY) && !lettings.open && !desk.busy();
    if opens && !lets(sim) {
        if sim.player().is_some() {
            note.show(NO_HOUSE.to_owned(), NOTE_SECONDS);
        }
        return;
    }
    if opens {
        if post.open {
            post.close(sim);
        }
        resting.panel = None;
        lettings.show(sim);
        return;
    }
    if !lettings.open {
        return;
    }
    if keys.just_pressed(KEY) || post.open || resting.panel.is_some() || desk.busy() {
        lettings.close();
        return;
    }
    let press = match lettings.repeat.steps(&keys, time.delta_secs()) {
        0 if keys.any_just_pressed(ENTER) => Press::Enter,
        0 if keys.any_just_pressed(REFUSE) => Press::Refuse,
        0 if keys.just_pressed(YES) => Press::Yes,
        0 => return,
        step if step < 0 => Press::Up,
        _ => Press::Down,
    };
    match lettings.press(press, sim, clock.paused) {
        Some(Ok(wish)) => clock.acts.push(wish),
        Some(Err(why)) => note.show(why, NOTE_SECONDS),
        None => {}
    }
}

/// Schließt im Beobachter und wenn das Haus weg ist, sonst folgt die Wahl den Zeilen. Ein Bild
/// des Beobachters zwischen zwei Bildern des Spielers schließt nichts.
fn settle(
    (sim, mode, clock): (Res<Sim>, Res<ViewMode>, Res<Clockwork>),
    mut lettings: ResMut<Lettings>,
) {
    if !lettings.open {
        return;
    }
    if !lets(&sim.0) || (*mode == ViewMode::Observer && !clock.held) {
        lettings.close();
    } else {
        lettings.follow(&sim.0);
    }
}

#[cfg(test)]
mod tests;
