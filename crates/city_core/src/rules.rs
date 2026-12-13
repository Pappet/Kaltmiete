//! Bausteine des Interaktionsvertrags: Bedingungen und Effekte.
//!
//! Der Vertrag ist für Spieler und NPCs identisch (Leitprinzip 2). Die
//! Varianten hier sind ein erster Ausschnitt aus dem Projektplan
//! (Kapitel „Smart Objects und Interaktionsvertrag“) und werden in
//! Phase 2a erweitert. Neue Varianten nur anhängen, nie umbenennen –
//! Content-Dateien und Speicherstände referenzieren sie über ihren Namen.

use serde::{Deserialize, Serialize};

/// Bedingung, die vor oder während einer Interaktion erfüllt sein muss.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Condition {
    /// Zustandsflag des Objekts ist gesetzt (z. B. `"broken"`).
    ObjectFlag(String),
    /// Akteur trägt einen Gegenstand mit diesem Tag.
    InventoryHasTag(String),
    /// Akteur darf das Objekt verändern (Eigentümer, beauftragter Handwerker,
    /// Mieter bei Kleinreparaturen in der eigenen Wohnung).
    MayModify,
    /// Zustandsflag des Objekts ist **nicht** gesetzt (z. B. `"broken"` für normale Nutzung).
    NotObjectFlag(String),
}

/// Wirkung einer abgeschlossenen (oder anteilig abgebrochenen) Interaktion.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Effect {
    /// Verbraucht einen Gegenstand mit diesem Tag aus dem Inventar.
    ConsumeTag(String),
    /// Setzt ein Zustandsflag des Objekts.
    SetFlag(String, bool),
    /// Setzt den Zustand (`condition`) des Objekts in den Grenzen `min..=max`;
    /// bei `by_quality` bestimmt die Ausführungsqualität den Punkt.
    SetCondition { min: u8, max: u8, by_quality: bool },
    /// Ändert ein Bedürfnis des Akteurs.
    ChangeNeed(String, i32),
    /// Ändert ein Bedürfnis kontinuierlich während der Interaktion (Punkte pro Spielstunde).
    ChangeNeedOverTime(String, f32),
}
