//! Viertel-Monitor als Bibliothek: Aufzeichnung und Datenaufbereitung,
//! getrennt vom Fenster und ohne egui testbar. Das Fenster steht in `main.rs`
//! und `src/draw/`.
//!
//! - [`history`] rückt die Simulation vor und zeichnet auf. Nur hier wird sie
//!   veränderlich geliehen; alle Ansichten lesen.
//! - [`views`]: Bewohner und Inventar.
//! - [`economy`]: Konten, Geldflüsse, Betriebe, Geld-Erhaltung.
//! - [`contracts`]: Mietverträge mit Rückstand, Mahnstufe, Kündigung, Auszug.
//! - [`buildings`]: Einheiten, Temperaturen, Mängel, Ereigniskette.
//! - [`warnings`]: was schiefläuft, mit Beginn und Ende.
//! - [`setup`]: Welt aus dem Szenario, Werte von `--tab` und `--unit`.
//!
//! Regeln und offene Fragen: `docs/decisions/0049-monitor-wirtschaft.md`.

pub mod buildings;
pub mod contracts;
pub mod economy;
pub mod history;
pub mod setup;
pub mod views;
pub mod warnings;

#[cfg(test)]
mod tests;
