//! Zeichnen der Ansichten Wirtschaft, Verträge, Gebäude und Warnungen und des
//! Verlaufs der Status-Effekte. Hier wird nur formatiert und gezeichnet;
//! gerechnet wird in der Bibliothek. Klicks gehen als Rückgabewert an das
//! Programm.

pub mod buildings;
pub mod chart;
pub mod contracts;
pub mod economy;
pub mod status;
pub mod warnings;

use city_tools_common::{section_label, tokens};
use eframe::egui::{self, RichText};

/// Zahl mit gedämpfter Beschriftung davor und, falls nicht leer, einer Notiz
/// dahinter.
fn stat(ui: &mut egui::Ui, label: &str, value: &str, note: &str) {
    ui.label(
        RichText::new(label.to_uppercase())
            .size(10.0)
            .color(tokens::ON_SURFACE_VARIANT),
    );
    ui.label(RichText::new(value).monospace().size(14.0));
    // Ein leeres Label bringt in umbrechenden Zeilen die Position durcheinander.
    if !note.is_empty() {
        ui.label(
            RichText::new(note)
                .monospace()
                .size(11.0)
                .color(tokens::ON_SURFACE_VARIANT),
        );
    }
}

/// Überschrift einer Karte.
fn heading(ui: &mut egui::Ui, text: &str) {
    section_label(ui, text);
    ui.add_space(2.0);
}

/// Gedämpfter Satz, wo eine Tabelle leer bliebe.
fn empty(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .size(12.0)
            .color(tokens::ON_SURFACE_VARIANT),
    );
}

/// Umschalter am rechten Rand der Zeile; `true` ist der zweite Zustand.
fn toggle_right(ui: &mut egui::Ui, second: &mut bool, labels: [&str; 2]) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        // Von rechts nach links gefüllt.
        if ui.selectable_label(*second, labels[1]).clicked() {
            *second = true;
        }
        if ui.selectable_label(!*second, labels[0]).clicked() {
            *second = false;
        }
    });
}
