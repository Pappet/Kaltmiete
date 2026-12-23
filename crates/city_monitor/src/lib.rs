//! Viertel-Monitor als Bibliothek: Aufzeichnung und Datenaufbereitung,
//! getrennt vom Fenster und ohne egui testbar (Umsetzungsplan M1,
//! Aufgabe 1.13; Issue #16). Das Fenster steht in `main.rs`.

pub mod buildings;
pub mod economy;
pub mod history;
pub mod setup;
pub mod views;

#[cfg(test)]
mod tests;
