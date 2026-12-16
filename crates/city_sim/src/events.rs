//! Ereignisse mit Priorität, die laufende Interaktionen unterbrechen können
//! (Umsetzungsplan M2, Aufgabe 2.2, Issue #48; Projektplan „Unterbrechungen“).
//!
//! Bisher steht hier nur die Art eines Ereignisses; Zustellung, Eingang und
//! Empfängerwahl folgen mit den Warteschlangen.

/// Art eines Ereignisses. Varianten nur anhängen (2.5 bringt „Laden
/// schließt“, 2.8 „dringender Mangel“).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EventKind {
    /// Vor einer Theke wartet Kundschaft, und ein Pflicht-Akteur (Personal)
    /// fehlt.
    CustomerWaiting,
}

impl EventKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            EventKind::CustomerWaiting => "Kunde wartet",
        }
    }
}
