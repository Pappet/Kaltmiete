//! Tasten, solange eine ganze Seite das Bild deckt (Rückblick, Menü).
//!
//! Die Seite leert Bevys Eingabe gleich nach dem Lesen: Kein anderes System sieht eine Taste,
//! auch nicht die, die schließt. Welche gehalten sind, merkt sich [`Shutter`]. Nach dem
//! Schließen gilt eine gehaltene Taste weiter als gehalten, aber nicht als neu gedrückt, auch
//! nicht über die Wiederholung der Tastatur.

use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;

/// Fenster wechseln, Bild aufnehmen: Damit bedient man nicht das Spiel.
pub const PASSIVE: [KeyCode; 7] = [
    KeyCode::ShiftLeft,
    KeyCode::ShiftRight,
    KeyCode::AltLeft,
    KeyCode::AltRight,
    KeyCode::SuperLeft,
    KeyCode::SuperRight,
    KeyCode::PrintScreen,
];

/// Solange eine davon gehalten ist, gilt der Druck dem Fenster: Alt+Tab, Super+Taste.
const WINDOWING: [KeyCode; 4] = [
    KeyCode::AltLeft,
    KeyCode::AltRight,
    KeyCode::SuperLeft,
    KeyCode::SuperRight,
];

/// Gehaltene Tasten hinter einer Seite.
#[derive(Clone, Debug, Default)]
pub struct Shutter {
    held: Vec<KeyCode>,
    /// Im letzten Bild geschlossen: Die gehaltenen Tasten gehen zurück.
    closing: bool,
}

/// Ein Druck in diesem Bild.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Press {
    pub key: KeyCode,
    /// Wiederholung einer gehaltenen Taste.
    pub repeat: bool,
    /// Was die Taste schreibt.
    pub text: Option<String>,
}

/// Was in diesem Bild ankam.
#[derive(Clone, Debug, Default)]
pub struct Presses {
    pub all: Vec<Press>,
    /// Es gilt dem Fenster, auch wenn Alt im selben Bild kommt oder geht.
    pub windowing: bool,
}

impl Presses {
    fn fresh(&self, key: KeyCode) -> bool {
        self.all.iter().any(|p| p.key == key && !p.repeat)
    }

    /// Eine neu gedrückte Taste, mit der man das Spiel bedient.
    pub fn any(&self) -> bool {
        let mut fresh = self.all.iter().filter(|p| !p.repeat);
        fresh.any(|p| !PASSIVE.contains(&p.key))
    }
}

impl Shutter {
    /// Die Seite geht auf.
    pub fn open(&mut self, keys: &ButtonInput<KeyCode>) {
        self.held = keys.get_pressed().copied().collect();
        self.closing = false;
    }

    /// Sie ist zu; das nächste Bild gibt die Tasten zurück ([`Self::hand_back`]).
    pub fn close(&mut self) {
        self.closing = true;
    }

    pub fn closing(&self) -> bool {
        self.closing
    }

    /// Hält er Alt oder Super?
    fn windowing(&self) -> bool {
        self.held.iter().any(|k| WINDOWING.contains(k))
    }

    /// Liest die Tasten eines Bilds. `lost`: Das Fenster hat den Fokus verloren.
    pub fn read<'a>(
        &mut self,
        events: impl Iterator<Item = &'a KeyboardInput>,
        lost: bool,
    ) -> Presses {
        let mut out = Presses {
            all: Vec::new(),
            windowing: lost || self.windowing(),
        };
        for event in events {
            let key = event.key_code;
            match event.state {
                ButtonState::Pressed => {
                    // Ein zweiter Druck ohne Loslassen ist die Wiederholung der Tastatur.
                    let repeat = self.held.contains(&key);
                    if !repeat {
                        self.held.push(key);
                    }
                    let text = event.text.as_ref().map(ToString::to_string);
                    out.all.push(Press { key, repeat, text });
                }
                ButtonState::Released => self.held.retain(|k| *k != key),
            }
            out.windowing |= self.windowing();
        }
        if lost {
            self.held.clear();
        }
        out
    }

    /// Im Bild nach dem Schließen: Was noch gehalten ist, gilt wieder als gehalten.
    pub fn hand_back(&mut self, presses: &Presses, keys: &mut ButtonInput<KeyCode>) {
        for key in std::mem::take(&mut self.held) {
            if !presses.fresh(key) {
                keys.press(key);
                keys.clear_just_pressed(key);
            }
        }
        // Wiederholt und schon losgelassen: Für Bevy war das ein neuer Druck.
        let repeated = presses.all.iter().filter(|p| p.repeat).map(|p| p.key);
        for key in repeated.filter(|&k| !presses.fresh(k)) {
            keys.clear_just_pressed(key);
        }
        self.closing = false;
    }
}

/// Leert Tasten und Maus für alle, die danach kommen.
pub fn swallow(
    keys: &mut ButtonInput<KeyCode>,
    buttons: &mut ButtonInput<MouseButton>,
    motion: &mut AccumulatedMouseMotion,
    scroll: &mut AccumulatedMouseScroll,
) {
    keys.reset_all();
    buttons.reset_all();
    (motion.delta, scroll.delta) = (Vec2::ZERO, Vec2::ZERO);
}
