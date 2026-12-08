//! Content-Editor – Rollen, Interaktionen, Tasks und Objekttypen bearbeiten (ab Phase 2b).
//!
//! Gerüst aus Phase 0. Vor dem Ausbau bekommt das Tool eine eigene kurze
//! Spezifikation (siehe docs/projektplan.md, Kapitel „Dedizierte Tools“).

use city_tools_common::{apply_spectrum, section_label, status_pill, studio_header, tokens};
use eframe::egui;

const TITLE: &str = "Content-Editor";

struct App;

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("header").show(ui, |ui| {
            studio_header(ui, TITLE, env!("CARGO_PKG_VERSION"));
        });
        egui::CentralPanel::default().show(ui, |ui| {
            section_label(ui, "Status");
            status_pill(ui, "Gerüst", tokens::TERTIARY);
            ui.add_space(8.0);
            ui.label("Rollen, Interaktionen, Tasks und Objekttypen bearbeiten (ab Phase 2b).");
        });
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions::default();
    eframe::run_native(
        TITLE,
        options,
        Box::new(|cc| {
            apply_spectrum(&cc.egui_ctx);
            Ok(Box::new(App))
        }),
    )
}
