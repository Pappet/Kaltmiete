//! Viertel-Monitor – Simulation beobachten, verstehen, debuggen (ab Phase 1).
//!
//! Gerüst aus Phase 0: Die Simulation läuft eingebettet (Phasen 1 bis 3);
//! die Live-Kopplung an das laufende Spiel folgt ab Phase 4. Vor dem Ausbau
//! bekommt das Tool eine eigene kurze Spezifikation (siehe
//! docs/projektplan.md, Kapitel „Viertel-Monitor im Detail“).

use city_content::Registry;
use city_core::SimTime;
use city_sim::SimWorld;
use city_tools_common::{apply_spectrum, section_label, status_pill, studio_header, tokens};
use eframe::egui::{self, RichText};

const TITLE: &str = "Viertel-Monitor";
const DISTRICT: &str = "mini";
const SEED: u64 = 1;

struct App {
    sim: SimWorld,
    running: bool,
    /// Spielminuten pro Bildschirmframe.
    minutes_per_frame: u64,
}

impl App {
    fn new(registry: &Registry) -> Self {
        let mut sim = SimWorld::new(SEED, registry);
        if let Err(e) = sim.populate_district(registry, DISTRICT) {
            eprintln!("Viertel `{DISTRICT}`: {e}");
            std::process::exit(2);
        }
        Self {
            sim,
            running: false,
            minutes_per_frame: 5,
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.running {
            let target = self.sim.now() + self.minutes_per_frame * SimTime::TICKS_PER_MINUTE;
            self.sim.run_until(target, true);
            ui.ctx().request_repaint();
        }

        egui::Panel::top("header").show(ui, |ui| {
            ui.horizontal(|ui| {
                studio_header(ui, TITLE, env!("CARGO_PKG_VERSION"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if self.running { "Pause" } else { "Start" };
                    if ui.button(label).clicked() {
                        self.running = !self.running;
                    }
                    ui.add(
                        egui::Slider::new(&mut self.minutes_per_frame, 1..=120)
                            .text("Spielmin./Frame"),
                    );
                });
            });
        });

        egui::CentralPanel::default().show(ui, |ui| {
            let (label, color) = if self.running {
                ("Läuft", tokens::PRIMARY)
            } else {
                ("Pausiert", tokens::TERTIARY)
            };
            status_pill(ui, label, color);
            ui.add_space(12.0);

            section_label(ui, "Spielzeit");
            ui.label(
                RichText::new(self.sim.now().to_string())
                    .monospace()
                    .size(22.0),
            );
            ui.add_space(12.0);

            section_label(ui, "Viertel");
            let agents = self.sim.agent_count();
            let hash = self.sim.state_hash();
            ui.label(
                RichText::new(format!(
                    "{agents} Bewohner   Seed {SEED}   Hash {hash:016x}"
                ))
                .monospace(),
            );
            ui.add_space(12.0);

            section_label(ui, "Bedürfnisse (Mittelwert)");
            egui::Grid::new("needs")
                .num_columns(2)
                .spacing([24.0, 4.0])
                .show(ui, |ui| {
                    for (id, value) in self.sim.need_averages() {
                        ui.label(id.to_uppercase());
                        ui.add(egui::ProgressBar::new(value / 100.0).text(format!("{value:5.1}")));
                        ui.end_row();
                    }
                });
        });
    }
}

fn main() -> eframe::Result {
    let registry = Registry::load_dir("content").unwrap_or_else(|e| {
        eprintln!("Content-Fehler: {e}\n(city_monitor im Repository-Wurzelverzeichnis starten)");
        std::process::exit(2);
    });
    eframe::run_native(
        TITLE,
        eframe::NativeOptions::default(),
        Box::new(move |cc| {
            apply_spectrum(&cc.egui_ctx);
            Ok(Box::new(App::new(&registry)))
        }),
    )
}
