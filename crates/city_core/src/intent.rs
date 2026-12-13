//! Intents: die einzige Schnittstelle, über die Spiel und Tools den
//! Simulationszustand verändern (Projektplan, „Datenfluss pro Tick“).
//!
//! Jeder Intent trägt einen Tick-Stempel und wird für Replays protokolliert.
//! Neue Varianten nur anhängen, nie umbenennen oder umsortieren – Replays und
//! Speicherstände referenzieren sie über ihren Namen.

use crate::geom::Vec3;
use crate::ids::ObjectId;
use serde::{Deserialize, Serialize};

/// Zeitfaktor-Stufe. Die Tick-Länge ist fest; die Stufe bestimmt nur, wie
/// viele Ticks pro Echtsekunde gerechnet werden, und die LOD-Regeln.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum TimeScale {
    /// 1:12 – normales Spielen, einzige Stufe mit manueller Steuerung.
    #[default]
    X1,
    /// 1:60 – Beobachtermodus, Warten.
    X5,
    /// 1:240 – Warten, Autopilot, automatische Interaktionen.
    X20,
    /// 1:1440 – Schlafen, Pendelschicht.
    X120,
    /// Unbegrenzt – Szenario-Runner, Einschwingen.
    Headless,
}

impl TimeScale {
    /// Ticks pro Echtsekunde; `None` für headless (so viele wie möglich).
    pub const fn ticks_per_real_second(self) -> Option<u32> {
        match self {
            TimeScale::X1 => Some(24),
            TimeScale::X5 => Some(120),
            TimeScale::X20 => Some(480),
            TimeScale::X120 => Some(2_880),
            TimeScale::Headless => None,
        }
    }
}

/// Eingabe an die Simulation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Intent {
    /// Pose des Spielers aus dem First-Person-Controller (pro Tick).
    /// Spielerbewegung ist Eingabe; die Simulation rechnet sie nicht nach.
    /// `position` in Metern (Augenhöhe), `yaw` und `pitch` in Grad
    /// (`yaw` 0° = Blick entlang −Z, positiv nach links; `pitch` positiv nach oben).
    PlayerPose {
        position: Vec3,
        yaw: f32,
        pitch: f32,
    },
    /// Beobachter-Fokus für die LOD-Zuweisung (bei Wechsel der 16-m-Zelle).
    SetFocus { position: Vec3 },
    /// Der Spieler wählt eine Interaktion an einem Smart Object.
    ChooseInteraction {
        object: ObjectId,
        interaction: String,
    },
    /// Wechsel der Zeitfaktor-Stufe.
    SetTimeScale(TimeScale),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x1_runs_24_ticks_per_second() {
        // 1:12 bei 0,5 Spielsekunden pro Tick: 12 / 0,5 = 24.
        assert_eq!(TimeScale::X1.ticks_per_real_second(), Some(24));
        assert_eq!(TimeScale::Headless.ticks_per_real_second(), None);
    }
}
