//! Tagesrückblick in der Ansicht (Notiz 0062): wann die Seite kommt und welche Taste sie
//! schließt.
//!
//! Sie öffnet, sobald die Simulation einen neuen Rückblick hat, also beim Aufwachen, nur zu
//! Fuß und nicht im Autopilot, außer nach der Räumung. Im Postfach öffnet `B` sie erneut, `U` schaltet das Öffnen von
//! selbst aus und an. Solange sie offen ist, pausiert der Takt; eine Pause von vorher bleibt.
//! Die Simulation erfährt nichts davon, ein Nachspielen bleibt also gleich.
//!
//! **Tasten.** [`guard`] läuft gleich nach Bevys Eingabe und leert sie, solange die Seite
//! offen ist: Kein anderes System sieht eine Taste, auch nicht die, die schließt. Welche
//! gehalten sind, merkt er sich selbst. Wer beim Öffnen `W` oder `E` hält, schließt damit
//! nicht, auch nicht über die Wiederholung der Tastatur; nach dem Schließen gilt eine
//! gehaltene Taste weiter als gehalten, aber nicht als neu gedrückt. Die ersten
//! [`LOCK_SECONDS`] zählt gar keine.
//!
//! Das Plugin gehört nur in Läufe mit Spieler und braucht das von `post`. In Aufnahmen ruht
//! es, die Serie öffnet und schließt selbst.

use bevy::app::RunFixedMainLoop;
use bevy::input::ButtonState;
use bevy::input::InputSystems;
use bevy::input::keyboard::{KeyboardFocusLost, KeyboardInput};
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use city_core::SimTime;
use city_sim::SimWorld;

use crate::autopilot::steers;
use crate::bridge::{BridgeSet, Clockwork, Sim};
use crate::player::{self, ViewMode, first_person};
use crate::post::{self, Post};
use crate::recap_text::Data;

/// So lange nach dem Öffnen schließt keine Taste (Echtsekunden).
pub const LOCK_SECONDS: f32 = 0.6;
/// Mehr zählt ein einzelnes Bild nicht, sonst hebt ein Hänger die Sperre auf.
const LONGEST_FRAME: f32 = 0.1;
/// Fenster wechseln, Bild aufnehmen: Damit bedient man nicht das Spiel.
const PASSIVE: [KeyCode; 7] = [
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

/// Stand der Seite, nie gespeichert.
#[derive(Resource, Clone, Debug)]
pub struct Review {
    pub open: bool,
    /// Kommt sie beim Aufwachen von selbst?
    pub auto: bool,
    /// Ende des letzten Rückblicks, den [`arrivals`] schon kennt; außen `None` vor dem
    /// ersten Bild.
    seen: Option<Option<SimTime>>,
    /// Pausierte das Spiel schon vorher?
    was_paused: bool,
    /// So lange steht sie schon (Sekunden).
    shown: f32,
    /// Gehaltene Tasten, solange [`guard`] die Eingabe leert.
    held: Vec<KeyCode>,
    /// Im letzten Bild geschlossen: Die gehaltenen Tasten gehen zurück.
    closing: bool,
}

impl Review {
    pub fn new(auto: bool) -> Self {
        Self {
            open: false,
            auto,
            seen: None,
            was_paused: false,
            shown: 0.0,
            held: Vec::new(),
            closing: false,
        }
    }

    /// Hält er Alt oder Super?
    fn windowing(&self) -> bool {
        self.held.iter().any(|k| WINDOWING.contains(k))
    }

    /// Gelten Tasten schon?
    pub fn unlocked(&self) -> bool {
        self.shown >= LOCK_SECONDS
    }

    pub(crate) fn show(&mut self, keys: &ButtonInput<KeyCode>, clock: &mut Clockwork) {
        self.open = true;
        self.shown = 0.0;
        self.held = keys.get_pressed().copied().collect();
        self.was_paused = clock.paused;
        clock.paused = true;
    }
}

/// Liest er gerade? Dann laufen Einblendungen nicht ab, er sieht sie noch nicht.
pub fn reading(review: Option<Res<Review>>) -> bool {
    review.is_some_and(|r| r.open)
}

/// Was auf der Seite steht, wenn es einen Rückblick gibt.
pub fn data(sim: &SimWorld) -> Option<Data<'_>> {
    Some(Data {
        closed: sim.player_recap()?.last.as_ref()?,
        messages: sim.player_messages().collect(),
        rent: sim.player_rent(),
        job: sim.player_job(),
        now: sim.now(),
    })
}

pub struct RecapPlugin {
    pub auto: bool,
}

impl Plugin for RecapPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Review::new(self.auto))
            .add_systems(PreUpdate, guard.after(InputSystems))
            .add_systems(
                RunFixedMainLoop,
                keys.run_if(first_person)
                    .after(post::keys)
                    .before(player::look)
                    .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
            )
            .add_systems(
                Update,
                arrivals.after(BridgeSet::Tick).before(BridgeSet::Scene),
            );
    }
}

/// Leert die Eingabe, solange die Seite offen ist, und schließt sie beim ersten neuen Druck.
#[allow(clippy::too_many_arguments)]
fn guard(
    mut events: MessageReader<KeyboardInput>,
    mut focus_lost: MessageReader<KeyboardFocusLost>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut buttons: ResMut<ButtonInput<MouseButton>>,
    mut motion: ResMut<AccumulatedMouseMotion>,
    mut scroll: ResMut<AccumulatedMouseScroll>,
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    time: Res<Time<Real>>,
    mut clock: ResMut<Clockwork>,
    mut review: ResMut<Review>,
) {
    let lost = focus_lost.read().count() > 0;
    if clock.held || !(review.open || review.closing) {
        events.clear();
        return;
    }
    let (mut fresh, mut repeated) = (Vec::new(), Vec::new());
    // Auch wenn Alt im selben Bild kommt oder geht.
    let mut windowing = lost || review.windowing();
    for event in events.read() {
        let key = event.key_code;
        match event.state {
            // Ein zweiter Druck ohne Loslassen ist die Wiederholung der Tastatur.
            ButtonState::Pressed if !review.held.contains(&key) => {
                review.held.push(key);
                fresh.push(key);
            }
            ButtonState::Pressed => repeated.push(key),
            ButtonState::Released => review.held.retain(|k| *k != key),
        }
        windowing |= review.windowing();
    }
    if lost {
        review.held.clear();
    }
    if !review.open {
        for key in std::mem::take(&mut review.held) {
            if !fresh.contains(&key) {
                keys.press(key);
                keys.clear_just_pressed(key);
            }
        }
        // Wiederholt und schon losgelassen: Für Bevy war das ein neuer Druck.
        for key in repeated.into_iter().filter(|k| !fresh.contains(k)) {
            keys.clear_just_pressed(key);
        }
        review.closing = false;
        return;
    }
    review.shown += time.delta_secs().min(LONGEST_FRAME);
    let pressed =
        fresh.iter().any(|k| !PASSIVE.contains(k)) || buttons.get_just_pressed().next().is_some();
    keys.reset_all();
    buttons.reset_all();
    (motion.delta, scroll.delta) = (Vec2::ZERO, Vec2::ZERO);
    let focused = window.is_none_or(|w| w.focused);
    if pressed && focused && !windowing && review.unlocked() {
        (review.open, review.closing) = (false, true);
        clock.paused = review.was_paused;
    }
}

/// `B` und `U` bei offenem Postfach, wenn es einen Rückblick gibt.
fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    (sim, post): (Res<Sim>, Res<Post>),
    mut clock: ResMut<Clockwork>,
    mut review: ResMut<Review>,
) {
    if clock.held || !post.open || window.is_some_and(|w| !w.focused) || data(&sim.0).is_none() {
        return;
    }
    if keys.just_pressed(KeyCode::KeyU) {
        review.auto = !review.auto;
    }
    if keys.just_pressed(KeyCode::KeyB) {
        review.show(&keys, &mut clock);
    }
}

/// Öffnet die Seite, wenn ein Rückblick dazukam. Was es beim Start schon gab, ist nicht neu.
/// Im Autopilot und im Beobachter kommt sie nicht: Sie hielte ein Spiel an, dem niemand
/// zusieht. Ausnahme ist die Räumung: Mit ihr endet der Autopilot und das Spiel für den
/// Spieler, zu Fuß kommt die Seite dann immer. Nachlesen lässt sie sich im Postfach.
pub fn arrivals(
    (sim, mode): (Res<Sim>, Res<ViewMode>),
    keys: Res<ButtonInput<KeyCode>>,
    mut clock: ResMut<Clockwork>,
    mut review: ResMut<Review>,
) {
    if clock.held {
        return;
    }
    let last = data(&sim.0).map(|d| d.closed.until);
    let Some(before) = review.seen.replace(last) else {
        return;
    };
    let steered = steers(&sim.0, &clock);
    let new = last.is_some() && last != before;
    if new && review.auto && !review.open && *mode == ViewMode::FirstPerson && !steered {
        review.show(&keys, &mut clock);
    }
}

#[cfg(test)]
mod tests;
