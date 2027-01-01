//! Protokoll der Intents, die die Ansicht an die Simulation sendet, und die
//! Pose, die daraus je Tick entsteht.
//!
//! Gesendet wird nur über `Clockwork::send` (`bridge`). Das Protokoll steht in
//! Sendereihenfolge; die Ticks steigen darin nie ab, und ein Hash steht vor den
//! Intents seines Ticks. So lässt sich die Fahrt in einer zweiten Simulation
//! nachspielen (Notiz 0041).

use bevy::prelude::*;
use city_core::{Intent, SimTime};
use city_save::session::Cadence;

/// Abstand der Hash-Einträge in Ticks: 10 Spielminuten, bei 1× 40 s (ohne
/// `--x1`).
pub const HASH_EVERY: u64 = 1_200;

/// Eintrag des Protokolls.
#[derive(Clone, Debug, PartialEq)]
pub enum LogEntry {
    /// Für diesen Tick gesendet, schon gerundet.
    Intent(SimTime, Intent),
    /// `SimWorld::state_hash` zu Beginn dieses Ticks, vor seinen Intents.
    Hash(SimTime, u64),
}

/// Protokoll im Speicher.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IntentLog {
    pub entries: Vec<LogEntry>,
    /// `false` (Spiel): nur Zeitfaktoren und Fokus, damit die Liste nicht mit
    /// jedem Tick wächst. `true` (Aufnahme): alles, mit Hashes; `recorder`
    /// leert die Liste in jedem Frame in die Datei.
    pub full: bool,
    /// Im Spiel mit Ständen (Notiz 0071): alles, mit Hashes vor und nach jedem Tick mit
    /// Intents. `session` leert die Liste in jedem Frame.
    pub dense: Option<Cadence>,
}

impl IntentLog {
    /// Trägt einen gesendeten Intent ein; Posen nur im vollen Protokoll.
    pub fn sent(&mut self, tick: SimTime, intent: Intent) {
        if let Some(cadence) = &mut self.dense {
            cadence.intent();
        }
        if self.full || self.dense.is_some() || !matches!(intent, Intent::PlayerPose { .. }) {
            self.entries.push(LogEntry::Intent(tick, intent));
        }
    }

    /// Beginnt bei `now` mit dem Zustands-Hash `hash` ein neues Protokoll. Zurück kommt der
    /// Rest des bisherigen, mit demselben Hash am Ende; leer, wenn keins lief.
    pub fn cut(&mut self, now: SimTime, hash: u64) -> Vec<LogEntry> {
        let mut before = std::mem::take(&mut self.entries);
        match &self.dense {
            Some(cadence) if cadence.lacks(now) => before.push(LogEntry::Hash(now, hash)),
            Some(_) => {}
            // Ohne Protokoll ist die Liste nur ein Merkzettel.
            None => before.clear(),
        }
        self.entries.push(LogEntry::Hash(now, hash));
        self.dense = Some(Cadence::at(now));
        before
    }

    /// Was seit dem letzten Aufruf ins Protokoll gehört; leer, wenn keins läuft.
    pub fn take(&mut self) -> Vec<LogEntry> {
        match self.dense {
            Some(_) => std::mem::take(&mut self.entries),
            None => Vec::new(),
        }
    }
}

/// Augen und Blick des Spielers, noch ungerundet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewPose {
    /// Augenpunkt (Meter, Welt).
    pub eye: Vec3,
    /// 0° = Blick entlang −Z, positiv nach links.
    pub yaw_deg: f32,
    /// Positiv nach oben.
    pub pitch_deg: f32,
}

impl ViewPose {
    pub fn intent(&self) -> Intent {
        Intent::PlayerPose {
            position: city_core::Vec3::new(self.eye.x, self.eye.y, self.eye.z),
            yaw: self.yaw_deg,
            pitch: self.pitch_deg,
        }
    }
}

/// Pose, die der Takt mit jedem Tick bei 1× sendet. `None`, solange kein
/// Spieler unterwegs ist.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct OutgoingPose(pub Option<ViewPose>);
