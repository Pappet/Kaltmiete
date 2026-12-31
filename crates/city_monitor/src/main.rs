//! Viertel-Monitor – Simulation beobachten, verstehen, debuggen: Bewohner,
//! Inventar, Wirtschaft, Mietverträge, Gebäude und Warnungen.
//!
//! ```text
//! cargo run -p city_monitor                                   # Mini-Viertel, Seed 1
//! cargo run -p city_monitor -- --scenario scenarios/mini_7_tage.ron
//! cargo run -p city_monitor -- --at 07:30 --search bäcker     # vorspulen, Bewohner wählen
//! cargo run -p city_monitor -- --day 2 --at 09:30 --search rentner
//! cargo run -p city_monitor -- --day 8 --at 12:00 --tab wirtschaft
//! cargo run -p city_monitor -- --scenario scenarios/heizung_reparatur.ron --day 2 --at 12:00 --unit mini/c_flat_1
//! cargo run -p city_monitor -- --scenario scenarios/zahlungsunfaehiger_mieter.ron --day 16 --at 12:00 --tab vertraege
//! cargo run -p city_monitor -- --scenario scenarios/heizungsausfall.ron --day 3 --at 12:00 --search erkältung
//! ```
//!
//! `--tab` nimmt `bewohner`, `inventar`, `wirtschaft`, `vertraege`, `gebaeude`
//! oder `warnungen`. `--unit` öffnet die Gebäude; steht `--tab` daneben, ist die
//! Einheit dort nur vorgewählt.
//!
//! Intents im Szenario (Fokus, Zeitfaktor) wendet der Monitor an; die
//! Detailstufe jedes Bewohners steht in der Liste und im Steckbrief.
//!
//! Die Simulation läuft eingebettet; die Live-Kopplung an das Spiel folgt ab
//! Phase 4. Aufzeichnung und Datenaufbereitung liegen testbar in der
//! Bibliothek `city_monitor`. Hier stehen Bedienung, Bewohner und Inventar,
//! das Zeichnen der übrigen Ansichten in `draw/`.

use city_content::{Registry, ScenarioDef};
use city_core::{AgentId, PlaceId, SimTime};
use city_monitor::buildings::{self, UnitRef, UnitRow};
use city_monitor::contracts::satisfaction_rules;
use city_monitor::economy::Scope;
use city_monitor::history::{AgentHistory, History};
use city_monitor::run::{Run, UnitChoice, Views};
use city_monitor::setup::{Tab, build_world, parse_tab, parse_unit, run_up, start_tab};
use city_monitor::views::{
    self, AgentDetail, AgentFilter, AgentRow, BarKind, CRITICAL_NEED, CandidateRow, DaySummary,
    GanttBar, GoodsCounterSummary, InventoryOverview, ItemRow, SICK_LABEL, clock, day_clock,
    lod_label, lod_summary, stuck_summary,
};
use city_monitor::warnings::{Jump, WarningKind};
use city_sim::scheduler::AgentIndex;
use city_sim::{BlockHardness, ItemStatus, Items, LodLevel, SimWorld, StatusEffects};
use city_tools_common::{
    apply_spectrum, card, pill_button, section_label, status_pill, studio_header, tokens,
};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
    pos2, vec2,
};
use std::time::Duration;

mod draw;
#[cfg(test)]
mod window_tests;

const TITLE: &str = "Viertel-Monitor";

/// So lange rechnet ein Zeitsprung je Bild. Danach zeichnet das Fenster und
/// nimmt Eingaben an.
const JUMP_BUDGET: Duration = Duration::from_millis(40);

/// Startzustand von der Kommandozeile: vorspulen, Bewohner, Ansicht und
/// Einheit wählen.
#[derive(Default)]
struct Start {
    /// Optionaler 1-basierter Zieltag (`--day`).
    day: Option<u64>,
    at: Option<(u64, u64)>,
    search: Option<String>,
    tab: Option<Tab>,
    /// Ungeprüft, die Einheiten kennt erst die Welt.
    unit: Option<String>,
}

/// Laufender Zeitsprung.
#[derive(Clone, Copy)]
struct TimeJump {
    from: SimTime,
    target: SimTime,
}

impl TimeJump {
    /// Zurückgelegter Anteil von 0 bis 1.
    fn progress(self, now: SimTime) -> f32 {
        (now - self.from) as f32 / (self.target - self.from).max(1) as f32
    }
}

struct App {
    run: Run,
    cache: Views,
    seed: u64,
    running: bool,
    /// Solange er läuft, ruhen Wiedergabe und Einzelschritte.
    jump: Option<TimeJump>,
    /// Spielminuten pro Bildschirmframe.
    minutes_per_frame: u64,
    jump_text: String,
    jump_error: bool,
    filter: AgentFilter,
    selected: Option<AgentId>,
    /// `--search`: Am Ende des Sprungs den ersten Treffer wählen, sofern bis
    /// dahin niemand einen Bewohner gewählt hat.
    select_match: bool,
    /// Angezeigter Spieltag (0-basiert); `None` folgt der Spielzeit.
    day: Option<u64>,
    /// Ausgewählte Entscheidung (Index in der Historie des Agenten).
    decision: Option<usize>,
    tab: Tab,
    show_goods_panel: bool,
    goods_total: bool,
    inv_unpaid_only: bool,
    economy_total: bool,
    /// Gewählte Einheit; `None`, bis die Gebäude einmal offen waren.
    unit: Option<UnitRef>,
    /// Die Liste soll einmal zur gewählten Einheit rollen.
    reveal_unit: bool,
    units_with_defects_only: bool,
    /// Raum der Temperaturkurve; `None` folgt dem kältesten.
    room: Option<PlaceId>,
    /// Ereigniskette nur für den gewählten Tag statt für den ganzen Lauf.
    chain_day: bool,
    warning_kind: Option<WarningKind>,
}

impl App {
    fn new(registry: Registry, scenario: &ScenarioDef, start: Start) -> Self {
        let mut sim = build_world(&registry, scenario).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(2);
        });
        let unit = start.unit.map(|text| {
            parse_unit(&sim, &text).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(2);
            })
        });
        let mut history = History::start(&mut sim);
        if let Err(e) = run_up(&mut sim, &mut history, &registry, scenario) {
            eprintln!("{e}");
            std::process::exit(2);
        }
        let select_match = start.search.is_some();
        let run = Run::new(registry, sim, history);
        let mut cache = Views::default();
        let selected = cache.agents(&run).first().map(|r| r.id);
        let mut app = Self {
            run,
            cache,
            seed: scenario.seed,
            running: false,
            jump: None,
            minutes_per_frame: 5,
            jump_text: "07:00".into(),
            jump_error: false,
            filter: AgentFilter {
                text: start.search.unwrap_or_default(),
                ..AgentFilter::default()
            },
            selected,
            select_match,
            day: None,
            decision: None,
            tab: start_tab(start.tab, unit.as_ref()),
            show_goods_panel: true,
            goods_total: false,
            inv_unpaid_only: false,
            economy_total: false,
            reveal_unit: unit.is_some(),
            unit,
            units_with_defects_only: false,
            room: None,
            chain_day: false,
            warning_kind: None,
        };
        let target = match (start.day, start.at) {
            (Some(day), Some((h, m))) => Some(SimTime::at(day.saturating_sub(1), h, m)),
            (Some(day), None) => Some(SimTime::at(day.saturating_sub(1), 0, 0)),
            (None, Some((h, m))) => Some(views::next_occurrence(app.run.now(), h, m)),
            (None, None) => None,
        };
        // Gerechnet wird erst im Fenster, damit es sofort offen ist.
        match target {
            Some(target) if target > app.run.now() => {
                app.jump = Some(TimeJump {
                    from: app.run.now(),
                    target,
                });
            }
            _ => app.finish_jump(),
        }
        app
    }

    /// Rechnet bis `target`; was nicht in ein Bild passt, in den nächsten.
    fn start_jump(&mut self, target: SimTime) {
        self.running = false;
        self.jump = Some(TimeJump {
            from: self.run.now(),
            target,
        });
        self.continue_jump(JUMP_BUDGET);
    }

    fn continue_jump(&mut self, budget: Duration) {
        if let Some(jump) = self.jump
            && self.run.advance_for(jump.target, budget)
        {
            self.finish_jump();
        }
    }

    /// Beendet den Sprung am Ziel oder, abgebrochen, wo er gerade steht.
    fn finish_jump(&mut self) {
        self.jump = None;
        if std::mem::take(&mut self.select_match) {
            let rows = self.cache.agents(&self.run);
            let found = rows.iter().find(|r| self.filter.matches(r));
            self.selected = found.map(|r| r.id).or(self.selected);
        }
    }

    fn step_minutes(&mut self, minutes: u64) {
        self.start_jump(self.run.now() + minutes * SimTime::TICKS_PER_MINUTE);
    }

    fn trigger_jump(&mut self) {
        let target = views::parse_jump(&self.jump_text, self.run.now());
        self.jump_error = target.is_none();
        if let Some(target) = target {
            self.start_jump(target);
        }
    }

    fn shown_day(&self) -> u64 {
        self.day.unwrap_or_else(|| self.run.now().day())
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.window(ui);
    }
}

impl App {
    /// Ein Bild des Fensters, ohne eframe auch im Test zu zeichnen.
    fn window(&mut self, ui: &mut egui::Ui) {
        if !ui.ctx().egui_wants_keyboard_input() {
            if ui.input(|i| i.key_pressed(egui::Key::Space)) {
                if self.jump.is_some() {
                    self.finish_jump();
                } else {
                    self.running = !self.running;
                }
            }
            if self.jump.is_none() && ui.input(|i| i.key_pressed(egui::Key::Period)) {
                self.step_minutes(1);
            }
        }

        if self.jump.is_some() {
            self.continue_jump(JUMP_BUDGET);
        } else if self.running {
            let target = self.run.now() + self.minutes_per_frame * SimTime::TICKS_PER_MINUTE;
            self.run.advance(target);
        }

        egui::Panel::top("header").show(ui, |ui| self.header(ui));
        // Erst hier: Auch die Knöpfe der Kopfzeile starten Sprünge.
        if self.running || self.jump.is_some() {
            ui.ctx().request_repaint();
        }
        if self.tab == Tab::Buildings {
            self.buildings_view(ui);
            return;
        }
        if matches!(self.tab, Tab::Agent | Tab::Inventory) {
            egui::Panel::left("agents")
                .default_size(320.0)
                .resizable(true)
                .show(ui, |ui| self.agent_list(ui));
            egui::Panel::bottom("goods_counters").show(ui, |ui| self.goods_counters_panel(ui));
        }
        egui::CentralPanel::default().show(ui, |ui| {
            self.central_tabs(ui);
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt(("detail", self.tab as u8))
                .show(ui, |ui| match self.tab {
                    Tab::Agent => self.detail(ui),
                    Tab::Inventory => self.inventory_view(ui),
                    Tab::Economy => self.economy_view(ui),
                    Tab::Contracts => self.contracts_view(ui),
                    Tab::Warnings => self.warnings_view(ui),
                    // Hat eine eigene Seitenleiste, siehe oben.
                    Tab::Buildings => {}
                });
        });
    }
}

// ---------------------------------------------------------------------------
// Zeitleiste
// ---------------------------------------------------------------------------

impl App {
    fn header(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            studio_header(ui, TITLE, env!("CARGO_PKG_VERSION"));
            ui.add_space(16.0);
            let (label, color) = if self.jump.is_some() {
                ("Springt", tokens::SECONDARY)
            } else if self.running {
                ("Läuft", tokens::PRIMARY)
            } else {
                ("Pausiert", tokens::TERTIARY)
            };
            status_pill(ui, label, color);
            ui.add_space(8.0);
            ui.label(
                RichText::new(self.run.now().to_string())
                    .monospace()
                    .size(15.0),
            );
            let warnings = self.run.history().warnings.counts();
            if warnings.active > 0 {
                let word = if warnings.active == 1 {
                    "Warnung"
                } else {
                    "Warnungen"
                };
                let color = if warnings.money_broken {
                    tokens::ERROR
                } else {
                    tokens::TERTIARY
                };
                ui.add_space(8.0);
                if pill_button(ui, &format!("{} {word}", warnings.active), color)
                    .on_hover_text("Warnungen zeigen")
                    .clicked()
                {
                    self.tab = Tab::Warnings;
                }
            }
            // Aktionen: Tempo und Sprung links, Einzelschritte und Start/Pause rechts.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(jump) = self.jump {
                    if self.jump_progress(ui, jump) {
                        self.finish_jump();
                    }
                    return;
                }
                let label = if self.running { "PAUSE" } else { "START" };
                if ui
                    .add(
                        egui::Button::new(RichText::new(label).strong())
                            .fill(tokens::PRIMARY_CONTAINER),
                    )
                    .on_hover_text("Leertaste: Start / Pause")
                    .clicked()
                {
                    self.running = !self.running;
                }
                if ui
                    .button("+1 STD")
                    .on_hover_text("Eine Spielstunde vorrücken")
                    .clicked()
                {
                    self.step_minutes(60);
                }
                if ui
                    .button("+10 MIN")
                    .on_hover_text("Zehn Spielminuten vorrücken")
                    .clicked()
                {
                    self.step_minutes(10);
                }
                if ui
                    .button("+1 MIN")
                    .on_hover_text("Taste „.“: Eine Spielminute vorrücken")
                    .clicked()
                {
                    self.step_minutes(1);
                }
                if ui.button("SPRINGEN").clicked() {
                    self.trigger_jump();
                }
                let edit = egui::TextEdit::singleline(&mut self.jump_text)
                    .desired_width(60.0)
                    .hint_text("HH:MM")
                    .font(egui::TextStyle::Monospace);
                let resp = ui.add(edit).on_hover_text(
                    "Uhrzeit HH:MM (nächstes Vorkommen) oder Tag HH:MM (z. B. 2 09:30) · Enter",
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.trigger_jump();
                }
                if self.jump_error {
                    ui.label(
                        RichText::new("Ziel > jetzt?")
                            .color(tokens::ERROR)
                            .size(11.0),
                    );
                }
                // Der Regler gibt nach, damit die Warnungspille links Platz hat.
                ui.spacing_mut().slider_width = (ui.available_width() - 150.0).clamp(24.0, 100.0);
                ui.add(egui::Slider::new(&mut self.minutes_per_frame, 1..=120).text("MIN/FRAME"));
            });
        });
        ui.add_space(6.0);
    }

    /// Fortschritt des Sprungs statt der Bedienung; `true` bricht ihn ab.
    fn jump_progress(&self, ui: &mut egui::Ui, jump: TimeJump) -> bool {
        let cancel = ui
            .button("ABBRECHEN")
            .on_hover_text("Leertaste: Hier anhalten, das Gerechnete bleibt");
        let progress = jump.progress(self.run.now());
        let width = (ui.available_width() - 8.0).clamp(80.0, 320.0);
        ui.add(
            egui::ProgressBar::new(progress)
                .desired_width(width)
                .fill(tokens::PRIMARY_CONTAINER)
                .text(format!(
                    "bis {} · {:.0} %",
                    day_clock(jump.target),
                    progress * 100.0
                )),
        );
        cancel.clicked()
    }

    // -----------------------------------------------------------------------
    // Agentenliste
    // -----------------------------------------------------------------------

    fn agent_list(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        section_label(ui, &format!("Bewohner · Seed {}", self.seed));
        ui.add_space(4.0);
        let rows = self.cache.agents(&self.run);
        let roles = views::filter_options(rows.iter().map(|r| r.role.as_ref()));
        let buildings = views::filter_options(rows.iter().map(|r| r.building.as_ref()));
        egui::Grid::new("filters").num_columns(2).show(ui, |ui| {
            ui.label("Rolle");
            combo(ui, "role", &mut self.filter.role, &roles, |id| {
                self.run
                    .registry()
                    .roles
                    .get(id)
                    .map_or(id.to_owned(), |r| r.name.clone())
            });
            ui.end_row();
            ui.label("Gebäude");
            combo(
                ui,
                "building",
                &mut self.filter.building,
                &buildings,
                |id| id.to_owned(),
            );
            ui.end_row();
            ui.label("Status");
            let effects: Vec<String> = self.run.registry().status_effects.keys().cloned().collect();
            combo(ui, "status", &mut self.filter.status, &effects, |id| {
                views::status_name(self.run.registry(), id)
            });
            ui.end_row();
            ui.label("Suche");
            ui.add(
                egui::TextEdit::singleline(&mut self.filter.text)
                    .hint_text("Name, Rolle, Ort, Task, Status")
                    .desired_width(160.0),
            );
            ui.end_row();
        });
        ui.checkbox(
            &mut self.filter.critical_only,
            format!("nur Bedürfnis kritisch (< {CRITICAL_NEED:.0})"),
        );
        ui.checkbox(&mut self.filter.unpaid_only, "nur mit unbezahlter Ware");
        ui.checkbox(&mut self.filter.sick_only, format!("nur {SICK_LABEL}"));
        ui.add_space(6.0);
        let shown: Vec<&AgentRow> = rows.iter().filter(|r| self.filter.matches(r)).collect();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{} von {}", shown.len(), rows.len()))
                    .monospace()
                    .color(tokens::ON_SURFACE_VARIANT),
            );
            if self.filter.is_active() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("ZURÜCKSETZEN").clicked() {
                        self.filter = AgentFilter::default();
                    }
                });
            }
        });
        ui.label(
            RichText::new(lod_summary(&rows))
                .monospace()
                .size(10.0)
                .color(tokens::ON_SURFACE_VARIANT),
        )
        .on_hover_text("Detailstufe aller Bewohner: LOD 0 geht mit Körper, LOD 2 nur gerechnet");
        let nav = self.run.sim().nav_stats();
        let color = match nav.stuck() {
            0 => tokens::ON_SURFACE_VARIANT,
            _ => tokens::ERROR,
        };
        ui.label(
            RichText::new(stuck_summary(self.run.sim(), &nav))
                .monospace()
                .size(10.0)
                .color(color),
        )
        .on_hover_text(
            "Körper in LOD 0, die durch Wände gingen, umgesetzt wurden oder viel zu spät ankamen",
        );
        ui.add_space(4.0);
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .id_salt("agent_list")
            .show(ui, |ui| {
                for row in shown {
                    let selected = self.selected == Some(row.id);
                    let fill = if selected {
                        tokens::SURFACE_HIGHEST
                    } else {
                        tokens::SURFACE_LOW
                    };
                    let mut frame = egui::Frame::new()
                        .fill(fill)
                        .inner_margin(egui::Margin::symmetric(8, 4));
                    if row.unpaid_qty > 0 {
                        frame = frame.stroke(Stroke::new(1.0, tokens::TERTIARY));
                    }
                    let response = frame
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&row.name).strong());
                                ui.label(
                                    RichText::new(&row.role_name)
                                        .size(11.0)
                                        .color(tokens::ON_SURFACE_VARIANT),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let color = match row.lod {
                                            LodLevel::Full => tokens::PRIMARY,
                                            LodLevel::Abstract => tokens::ON_SURFACE_VARIANT,
                                        };
                                        ui.label(
                                            RichText::new(lod_label(row.lod))
                                                .monospace()
                                                .size(10.0)
                                                .color(color),
                                        );
                                    },
                                );
                            });
                            ui.horizontal(|ui| {
                                let prefix = if row.travelling { "→ " } else { "" };
                                ui.label(
                                    RichText::new(format!("{prefix}{}", row.task))
                                        .monospace()
                                        .size(11.0),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            RichText::new(&row.place)
                                                .monospace()
                                                .size(10.0)
                                                .color(tokens::ON_SURFACE_VARIANT),
                                        );
                                    },
                                );
                            });
                            if let Some(unpaid) = &row.unpaid_summary {
                                ui.label(
                                    RichText::new(format!("● UNBEZAHLT: {unpaid}"))
                                        .size(11.0)
                                        .color(tokens::TERTIARY),
                                );
                            } else if row.bag_qty > 0 {
                                ui.label(
                                    RichText::new(format!("Tasche: {} Stk.", row.bag_qty))
                                        .size(10.0)
                                        .color(tokens::ON_SURFACE_VARIANT),
                                );
                            }
                            if row.sick || !row.status.is_empty() {
                                ui.horizontal(|ui| {
                                    if row.sick {
                                        ui.label(
                                            RichText::new(SICK_LABEL.to_uppercase())
                                                .size(11.0)
                                                .color(tokens::ERROR),
                                        );
                                    }
                                    for s in &row.status {
                                        ui.label(
                                            RichText::new(format!(
                                                "● {} {:.0} %",
                                                s.name,
                                                s.intensity * 100.0
                                            ))
                                            .size(11.0)
                                            .color(tokens::TERTIARY),
                                        );
                                    }
                                });
                            }
                            if !row.critical.is_empty() {
                                ui.label(
                                    RichText::new(format!(
                                        "⚠ KRITISCH: {}",
                                        row.critical.join(", ")
                                    ))
                                    .size(11.0)
                                    .color(tokens::ERROR),
                                );
                            }
                        })
                        .response
                        .interact(Sense::click());
                    if response.clicked() {
                        clicked = Some(row.id);
                    }
                    ui.add_space(2.0);
                }
            });
        if let Some(id) = clicked {
            self.jump_to_agent(id);
        }
    }

    // -----------------------------------------------------------------------
    // Ansichten-Leiste & Tag-Auswahl
    // -----------------------------------------------------------------------

    fn central_tabs(&mut self, ui: &mut egui::Ui) {
        let day = self.shown_day();
        let (total_qty, unpaid_qty) = {
            let items = self.run.sim().world().resource::<Items>();
            let mut total = 0_u32;
            let mut unpaid = 0_u32;
            for (_, item) in items.iter() {
                total += item.qty;
                if matches!(item.status, ItemStatus::Unpaid { .. }) {
                    unpaid += item.qty;
                }
            }
            (total, unpaid)
        };
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let warnings = self.run.history().warnings.counts();
            for (tab, _) in Tab::ALL {
                let label = match tab {
                    Tab::Agent => "BEWOHNER".into(),
                    Tab::Inventory if total_qty > 0 => format!("INVENTAR ({total_qty})"),
                    Tab::Inventory => "INVENTAR".into(),
                    Tab::Economy => "WIRTSCHAFT".into(),
                    Tab::Contracts => "VERTRÄGE".into(),
                    Tab::Buildings => "GEBÄUDE".into(),
                    Tab::Warnings => {
                        format!("WARNUNGEN ({} / {})", warnings.active, warnings.total)
                    }
                };
                let fill = if self.tab == tab {
                    tokens::SURFACE_HIGHEST
                } else {
                    tokens::SURFACE_LOW
                };
                let button = ui.add(egui::Button::new(RichText::new(label).strong()).fill(fill));
                let button = match tab {
                    Tab::Warnings => button.on_hover_text("aktiv / gesamt im Lauf"),
                    _ => button,
                };
                if button.clicked() {
                    self.tab = tab;
                }
            }
            if unpaid_qty > 0 {
                status_pill(ui, &format!("{unpaid_qty} unbezahlt"), tokens::TERTIARY);
            }
            // Die Warnungen gelten für den ganzen Lauf, die Verträge für jetzt.
            if matches!(self.tab, Tab::Contracts | Tab::Warnings) {
                return;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let following = self.day.is_none();
                if ui.selectable_label(following, "HEUTE").clicked() {
                    self.day = None;
                    self.decision = None;
                }
                if ui
                    .add_enabled(day < self.run.now().day(), egui::Button::new("▶"))
                    .clicked()
                {
                    self.day = Some(day + 1);
                    self.decision = None;
                }
                ui.label(RichText::new(format!("TAG {}", day + 1)).monospace());
                if ui.add_enabled(day > 0, egui::Button::new("◀")).clicked() {
                    self.day = Some(day - 1);
                    self.decision = None;
                }
            });
        });
    }

    // -----------------------------------------------------------------------
    // Warenzähler-Panel
    // -----------------------------------------------------------------------

    fn goods_counters_panel(&mut self, ui: &mut egui::Ui) {
        let day = self.shown_day();
        let summary = self
            .cache
            .goods(&self.run, (!self.goods_total).then_some(day));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let scope = if self.goods_total {
                "Gesamt".into()
            } else {
                format!("Tag {}", day + 1)
            };
            section_label(ui, &format!("Warenzähler · {scope}"));
            ui.add_space(10.0);
            ui.label(
                RichText::new(format!(
                    "Einkäufe {} · Umsatz {} · Rückgaben {} · Verzehr {}",
                    summary.total_sold,
                    summary.total_revenue,
                    summary.total_returned,
                    summary.total_consumed
                ))
                .monospace()
                .size(11.0)
                .color(if summary.total_returned > 0 {
                    tokens::TERTIARY
                } else {
                    tokens::ON_SURFACE
                }),
            );
            let past_day = !self.goods_total && day < self.run.now().day();
            if !summary.conservation_gaps.is_empty() || summary.ownerless > 0 {
                let text = if past_day {
                    "Erhaltung verletzt (aktuell)"
                } else {
                    "Erhaltung verletzt"
                };
                status_pill(ui, text, tokens::ERROR);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let toggle = if self.show_goods_panel {
                    "▾ EINKLAPPEN"
                } else {
                    "▸ AUFKLAPPEN"
                };
                if ui.small_button(toggle).clicked() {
                    self.show_goods_panel = !self.show_goods_panel;
                }
                if ui.selectable_label(self.goods_total, "GESAMT").clicked() {
                    self.goods_total = true;
                }
                if ui
                    .selectable_label(!self.goods_total, format!("TAG {}", day + 1))
                    .clicked()
                {
                    self.goods_total = false;
                }
            });
        });
        if self.show_goods_panel {
            let past_day = !self.goods_total && day < self.run.now().day();
            ui.add_space(4.0);
            draw_goods_counters(ui, &summary, past_day);
        }
        ui.add_space(4.0);
    }

    // -----------------------------------------------------------------------
    // Inventar-Ansicht
    // -----------------------------------------------------------------------

    fn inventory_view(&mut self, ui: &mut egui::Ui) {
        let overview = self.cache.inventory(&self.run);
        ui.add_space(4.0);
        let jump_to = draw_inventory_view(ui, &overview, &mut self.inv_unpaid_only);
        if let Some(agent_id) = jump_to {
            self.jump_to_agent(agent_id);
        }
    }

    // -----------------------------------------------------------------------
    // Wirtschaft, Verträge, Gebäude, Warnungen
    // -----------------------------------------------------------------------

    fn economy_view(&mut self, ui: &mut egui::Ui) {
        let day = self.shown_day();
        let scope = if self.economy_total {
            Scope::Total
        } else {
            Scope::Day(day)
        };
        let view = self.cache.economy(&self.run, scope);
        draw::economy::show(ui, &view, day, &mut self.economy_total);
    }

    fn contracts_view(&mut self, ui: &mut egui::Ui) {
        let view = self.cache.contracts(&self.run);
        let Some(click) = draw::contracts::show(ui, &view) else {
            return;
        };
        // Die Verträge zeigen jetzt, also auch das Ziel: Sonst bliebe nach einem
        // Weggezogenen dessen letzter Tag stehen.
        self.day = None;
        match click {
            draw::contracts::Click::Agent(agent) => self.jump_to_agent(agent),
            draw::contracts::Click::Unit(unit) => self.open_unit(UnitRef::Unit(unit)),
        }
    }

    /// Links die Einheiten, rechts die gewählte.
    fn buildings_view(&mut self, ui: &mut egui::Ui) {
        let units = self.cache.units(&self.run);
        // Beim ersten Öffnen dorthin, wo etwas kaputt ist. Während eines Sprungs
        // nur vorläufig: Gemeint ist der Zustand am Ziel.
        let broken = || units.iter().find(|u| u.open_defects > 0);
        let first = || broken().or(units.first()).map(|u| u.key.clone());
        let unit = self.unit.clone().or_else(first);
        if self.jump.is_none() {
            self.unit.clone_from(&unit);
        }
        egui::Panel::left("units")
            .default_size(272.0)
            .resizable(true)
            .show(ui, |ui| {
                let clicked = draw::buildings::unit_list(
                    ui,
                    &units,
                    unit.as_ref(),
                    std::mem::take(&mut self.reveal_unit),
                    &mut self.units_with_defects_only,
                );
                if let Some(unit) = clicked {
                    self.show_unit(unit);
                }
            });
        egui::CentralPanel::default().show(ui, |ui| {
            self.central_tabs(ui);
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt("unit_detail")
                .show(ui, |ui| {
                    let selected = units.iter().find(|u| Some(&u.key) == unit.as_ref());
                    match selected {
                        Some(unit) => self.unit_detail(ui, unit),
                        None => {
                            ui.label("Keine Einheit ausgewählt.");
                        }
                    }
                });
        });
    }

    fn unit_detail(&mut self, ui: &mut egui::Ui, unit: &UnitRow) {
        let day = self.shown_day();
        let days = if self.chain_day {
            day..day + 1
        } else {
            0..self.run.now().day() + 1
        };
        let coldest = buildings::coldest_room(unit).map(|room| room.place);
        let room = self.room.or(coldest);
        let choice = UnitChoice {
            unit: unit.key.clone(),
            heated: unit.heated,
            room,
            day,
            chain: days,
        };
        let selected = draw::buildings::Selected {
            unit,
            view: &self.cache.unit(&self.run, choice),
            rules: satisfaction_rules(self.run.sim()),
            room,
            day,
        };
        match draw::buildings::unit(ui, &selected, &mut self.chain_day) {
            Some(draw::buildings::Click::Agent(agent)) => self.jump_to_agent(agent),
            Some(draw::buildings::Click::Room(room)) => self.room = Some(room),
            None => {}
        }
    }

    fn warnings_view(&mut self, ui: &mut egui::Ui) {
        let rows = self.cache.warnings(&self.run, self.warning_kind);
        let counts = self.run.history().warnings.counts();
        let jump = draw::warnings::show(ui, &rows, counts, &mut self.warning_kind);
        let Some(jump) = jump else {
            return;
        };
        self.day = jump.day_after(self.day);
        match jump {
            Jump::Agent(agent) => self.jump_to_agent(agent),
            Jump::Unit(unit) => self.open_unit(unit),
            Jump::Economy => self.tab = Tab::Economy,
        }
    }

    /// Öffnet den Bewohner.
    fn jump_to_agent(&mut self, agent: AgentId) {
        self.day = views::day_for_agent(self.run.history(), agent, self.day);
        self.selected = Some(agent);
        self.select_match = false;
        self.decision = None;
        self.tab = Tab::Agent;
    }

    /// Wechselt zu den Gebäuden und rollt zur Einheit.
    fn open_unit(&mut self, unit: UnitRef) {
        self.show_unit(unit);
        self.reveal_unit = true;
        self.tab = Tab::Buildings;
    }

    fn show_unit(&mut self, unit: UnitRef) {
        self.unit = Some(unit);
        self.room = None;
    }

    // -----------------------------------------------------------------------
    // Detail: Steckbrief, Gantt, Bedürfnisse, Entscheidungen
    // -----------------------------------------------------------------------

    fn detail(&mut self, ui: &mut egui::Ui) {
        let Some(id) = self.selected else {
            ui.label("Kein Bewohner ausgewählt.");
            return;
        };
        let Some(agent) = self.run.history().agents.get(&id) else {
            return;
        };
        // Für Weggezogene steht die Zeit still.
        let now = agent.until(self.run.now());
        let day = self.shown_day();
        ui.add_space(4.0);
        let summary = views::day_summary(agent, day, now);
        if let Some(detail) = self.cache.agent(&self.run, id).as_ref() {
            let age = detail.age.map(|a| format!("{a} J. · ")).unwrap_or_default();
            let about = format!("{age}{} · {} · {id}", detail.role_name, detail.place);
            draw_agent_head(ui, &detail.name, &about);
            if let Some(note) = views::control_note(self.run.sim(), id) {
                ui.label(RichText::new(note).color(tokens::PRIMARY));
                ui.add_space(6.0);
            }
            draw_profile(ui, detail, &summary);
        } else if let Some(departed) = views::departed(self.run.history(), id) {
            let from = departed.unit.map(|u| format!(" aus {}", u.0));
            let left = day_clock(departed.left);
            let about = format!("weggezogen {left}{} · {id}", from.unwrap_or_default());
            draw_agent_head(ui, &departed.name, &about);
            card(ui, |ui| draw_day_summary(ui, &summary));
        }
        ui.add_space(10.0);

        section_label(
            ui,
            "Tagesablauf · Plan oben, Tasks unten · Klick wählt Entscheidung",
        );
        let gantt = views::gantt_day(agent.plans.get(&day), &agent.tasks, day, now);
        let from = SimTime::at(day, 0, 0);
        let to = SimTime::at(day + 1, 0, 0);
        let today: Vec<usize> = (0..agent.decisions.len())
            .filter(|&i| (from..to).contains(&agent.decisions[i].at))
            .collect();
        // Ohne Auswahl zeigt die Tabelle die letzte Entscheidung des Tages.
        let mut shown = self
            .decision
            .filter(|i| today.contains(i))
            .or(today.last().copied());
        let selected_task =
            shown.and_then(|i| views::task_for_decision(&agent.tasks, &agent.decisions[i]));
        let highlight = shown.map(|i| agent.decisions[i].at);
        if let Some(clicked_task) = draw_gantt(
            ui,
            self.run.sim(),
            &gantt.plan,
            &gantt.tasks,
            &agent.tasks,
            day,
            now,
            highlight,
            selected_task,
        ) && let Some(dec_idx) =
            views::decision_for_task(&agent.decisions, &agent.tasks[clicked_task])
        {
            self.decision = Some(dec_idx);
            shown = Some(dec_idx);
        }
        draw_gantt_legend(ui);
        let highlight = shown.map(|i| agent.decisions[i].at);
        ui.add_space(12.0);

        section_label(
            ui,
            &format!("Bedürfnisse · kritische Schwelle bei {CRITICAL_NEED:.0}"),
        );
        let world = self.run.sim().world();
        let entity = world.resource::<AgentIndex>().0.get(&id).copied();
        let live_needs = entity
            .and_then(|e| self.run.sim().needs_now(e))
            .map(|n| n.values);
        draw_needs(ui, agent, day, now, live_needs.as_ref(), highlight);
        let live_status = entity.and_then(|e| world.get::<StatusEffects>(e));
        let status = views::status_series(agent, self.run.registry(), day, now, live_status);
        if !status.is_empty() {
            ui.add_space(12.0);
            section_label(
                ui,
                "Status-Effekte · Intensität · rote Linie: Grenze für die Krankmeldung",
            );
            let mut marks = vec![(now, tokens::SECONDARY)];
            marks.extend(highlight.map(|at| (at, tokens::PRIMARY)));
            draw::status::show(ui, &status, day, &marks);
        }
        ui.add_space(12.0);

        let mut picked = None;
        let current_pos = shown.and_then(|s| today.iter().position(|&i| i == s));
        ui.horizontal(|ui| {
            section_label(ui, &format!("Entscheidungsprotokoll · {}", today.len()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let can_next = current_pos.is_some_and(|p| p + 1 < today.len());
                if ui
                    .add_enabled(can_next, egui::Button::new("NÄCHSTE ▶"))
                    .clicked()
                    && let Some(p) = current_pos
                {
                    picked = Some(today[p + 1]);
                }
                let can_prev = current_pos.is_some_and(|p| p > 0);
                if ui
                    .add_enabled(can_prev, egui::Button::new("◀ VORHERIGE"))
                    .clicked()
                    && let Some(p) = current_pos
                {
                    picked = Some(today[p - 1]);
                }
            });
        });
        if agent.lost_decisions {
            ui.label(
                RichText::new("⚠ Lücke: Ringpuffer übergelaufen, Tempo verringern")
                    .color(tokens::TERTIARY),
            );
        }
        egui::ScrollArea::vertical()
            .id_salt("decisions")
            .max_height(220.0)
            .show(ui, |ui| {
                egui::Grid::new("decision_list")
                    .num_columns(4)
                    .spacing([16.0, 2.0])
                    .show(ui, |ui| {
                        for &i in today.iter().rev() {
                            let d = &agent.decisions[i];
                            let selected = shown == Some(i);
                            let block_text = d
                                .block
                                .map(|(k, h)| {
                                    format!(
                                        "{} · {}",
                                        views::block_name(k),
                                        views::hardness_name(h)
                                    )
                                })
                                .unwrap_or_else(|| "kein Plan".into());
                            let r1 = ui
                                .selectable_label(selected, RichText::new(clock(d.at)).monospace());
                            let r2 = ui.selectable_label(selected, views::trigger_name(d.trigger));
                            let r3 = ui.selectable_label(selected, block_text);
                            let r4 = ui.selectable_label(selected, views::outcome_text(d));
                            if r1.clicked() || r2.clicked() || r3.clicked() || r4.clicked() {
                                picked = Some(i);
                            }
                            ui.end_row();
                        }
                    });
            });
        if let Some(i) = picked {
            self.decision = Some(i);
        }
        ui.add_space(10.0);
        if let Some(d) = picked.or(shown).map(|i| &agent.decisions[i]) {
            section_label(
                ui,
                &format!(
                    "Kandidaten um {} · {} bewertet · Zufallswurf {} · nächster Weckpunkt {}",
                    clock(d.at),
                    d.considered,
                    d.roll.map_or("–".into(), |r| format!("{r:.3}")),
                    clock(d.next_wake),
                ),
            );
            let rows = views::candidate_rows(
                d,
                |o| views::object_name(self.run.sim(), o),
                |p| views::place_name(self.run.sim(), p),
            );
            draw_candidates(ui, &rows, d.roll);
        } else {
            ui.label(
                RichText::new("An diesem Tag noch keine Entscheidung.")
                    .color(tokens::ON_SURFACE_VARIANT),
            );
        }
    }
}

/// Name und eine gedämpfte Zeile dahinter.
fn draw_agent_head(ui: &mut egui::Ui, name: &str, about: &str) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).size(20.0).strong());
        ui.label(RichText::new(about).color(tokens::ON_SURFACE_VARIANT));
    });
    ui.add_space(6.0);
}

/// Kennzahlen des Tages.
fn draw_day_summary(ui: &mut egui::Ui, summary: &DaySummary) {
    ui.horizontal_wrapped(|ui| {
        let mut line = format!(
            "TAG: {} Entsch. · Weg {:.0} min · Schlaf {:.1} h",
            summary.decisions,
            summary.travel_minutes,
            summary.sleep_minutes / 60.0
        );
        if summary.queued_minutes > 0.05 {
            line.push_str(&format!(" · Schlange {:.1} min", summary.queued_minutes));
        }
        if summary.waiting_minutes > 0.05 {
            line.push_str(&format!(" · wartet {:.1} min", summary.waiting_minutes));
        }
        ui.label(
            RichText::new(line)
                .monospace()
                .size(11.0)
                .color(tokens::ON_SURFACE_VARIANT),
        );
        if summary.aborts > 0 {
            ui.label(
                RichText::new(format!("· ⚠ {} ABBR.", summary.aborts))
                    .monospace()
                    .size(11.0)
                    .color(tokens::ERROR),
            );
        }
        if !summary.critical_needs.is_empty() {
            ui.label(
                RichText::new(format!(
                    "· ⚠ KRITISCH: {}",
                    summary.critical_needs.join(", ")
                ))
                .size(11.0)
                .color(tokens::ERROR),
            );
        }
    });
}

fn draw_profile(ui: &mut egui::Ui, detail: &AgentDetail, summary: &DaySummary) {
    egui::Frame::new()
        .fill(tokens::SURFACE_LOW)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("STATUS").size(10.0).color(tokens::ON_SURFACE_VARIANT));
                ui.label(RichText::new(&detail.task_status).monospace().size(11.0));
                ui.label(
                    RichText::new(format!("· {}", lod_label(detail.lod)))
                        .monospace()
                        .size(11.0)
                        .color(tokens::ON_SURFACE_VARIANT),
                );
                if let Some(wake) = detail.next_wake {
                    ui.label(
                        RichText::new(format!("· WECK {}", clock(wake)))
                            .monospace()
                            .size(11.0)
                            .color(tokens::ON_SURFACE_VARIANT),
                    );
                }
                if let Some(home) = &detail.home {
                    let hh = detail
                        .household_unit
                        .as_deref()
                        .map(|u| format!(" ({u}, {} Pers.)", detail.household_size))
                        .unwrap_or_default();
                    ui.label(
                        RichText::new(format!("· WOHNUNG {home}{hh}"))
                            .size(11.0)
                            .color(tokens::ON_SURFACE_VARIANT),
                    );
                }
                if let Some(work) = &detail.workplace {
                    ui.label(
                        RichText::new(format!("· ARBEIT {work}"))
                            .size(11.0)
                            .color(tokens::ON_SURFACE_VARIANT),
                    );
                }
            });
            draw_day_summary(ui, summary);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("TASCHE")
                        .size(10.0)
                        .color(tokens::ON_SURFACE_VARIANT),
                );
                if detail.bag.is_empty() {
                    ui.label(
                        RichText::new("leer")
                            .size(11.0)
                            .color(tokens::ON_SURFACE_VARIANT),
                    );
                } else {
                    for item in &detail.bag {
                        draw_bag_chip(ui, item);
                    }
                }
            });
            egui::CollapsingHeader::new(
                RichText::new("Persönlichkeit & bekannte Orte")
                    .size(11.0)
                    .color(tokens::ON_SURFACE_VARIANT),
            )
            .id_salt("agent_profile_extra")
            .default_open(false)
            .show(ui, |ui| {
                if let Some(p) = detail.personality {
                    ui.label(
                        RichText::new(format!(
                            "Geselligkeit {:+.2} · Gewissenhaftigkeit {:+.2} · Aktivität {:+.2} · Sparsamkeit {:+.2} · Neugier {:+.2}",
                            p.sociability,
                            p.conscientiousness,
                            p.activity,
                            p.thrift,
                            p.curiosity
                        ))
                        .monospace()
                        .size(11.0),
                    );
                }
                if !detail.known_permanent.is_empty() {
                    ui.label(
                        RichText::new(format!(
                            "Dauerhaft bekannt: {}",
                            detail.known_permanent.join(", ")
                        ))
                        .size(11.0)
                        .color(tokens::ON_SURFACE_VARIANT),
                    );
                }
                if !detail.known_recent.is_empty() {
                    ui.label(
                        RichText::new(format!(
                            "Zuletzt besucht: {}",
                            detail.known_recent.join(", ")
                        ))
                        .size(11.0)
                        .color(tokens::ON_SURFACE_VARIANT),
                    );
                }
            });
        });
}

fn draw_bag_chip(ui: &mut egui::Ui, item: &ItemRow) {
    if let Some(src) = &item.unpaid {
        let place = src
            .display_place
            .as_deref()
            .map(|p| format!(" @ {p}"))
            .unwrap_or_default();
        let resp = egui::Frame::new()
            .fill(Color32::from_rgb(0x3a, 0x24, 0x05))
            .stroke(Stroke::new(1.0, tokens::TERTIARY))
            .inner_margin(egui::Margin::symmetric(6, 2))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "● UNBEZAHLT · {}× {} ({}) · aus {}",
                        item.qty, item.good_name, item.total_price, src.display_name
                    ))
                    .size(11.0)
                    .color(tokens::TERTIARY),
                );
            })
            .response;
        resp.on_hover_text(format!(
            "{} ({}) · Posten {} · Eigentümer: {} · Auslage: {} ({}){place}",
            item.good_name, item.good, item.id, item.owner, src.display_name, src.display_id
        ));
    } else {
        let resp = egui::Frame::new()
            .fill(tokens::SURFACE_CONTAINER)
            .inner_margin(egui::Margin::symmetric(6, 2))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "{}× {} · {} ({})",
                        item.qty, item.good_name, item.status_label, item.owner
                    ))
                    .size(11.0),
                );
            })
            .response;
        resp.on_hover_text(format!(
            "{} ({}) · Posten {} · Wert: {}",
            item.good_name, item.good, item.id, item.total_price
        ));
    }
}

fn draw_goods_counters(ui: &mut egui::Ui, summary: &GoodsCounterSummary, past_day: bool) {
    egui::Frame::new()
        .fill(tokens::SURFACE_LOW)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.columns(4, |cols| {
                cols[0].label(
                    RichText::new(format!("EINKÄUFE ({})", summary.total_sold))
                        .size(10.0)
                        .color(tokens::ON_SURFACE_VARIANT),
                );
                egui::ScrollArea::vertical()
                    .id_salt("gc_sales")
                    .max_height(88.0)
                    .show(&mut cols[0], |ui| {
                        if summary.sales.is_empty() {
                            ui.label(
                                RichText::new("keine Einkäufe")
                                    .size(11.0)
                                    .color(tokens::ON_SURFACE_VARIANT),
                            );
                        } else {
                            for s in &summary.sales {
                                ui.label(
                                    RichText::new(format!(
                                        "{}: {}× {}",
                                        s.business, s.qty, s.good_name
                                    ))
                                    .monospace()
                                    .size(11.0),
                                );
                            }
                        }
                    });

                cols[1].label(
                    RichText::new(format!("UMSATZ ({})", summary.total_revenue))
                        .size(10.0)
                        .color(tokens::ON_SURFACE_VARIANT),
                );
                egui::ScrollArea::vertical()
                    .id_salt("gc_revenue")
                    .max_height(88.0)
                    .show(&mut cols[1], |ui| {
                        if summary.revenues.is_empty() {
                            ui.label(
                                RichText::new("0,00 €")
                                    .monospace()
                                    .size(11.0)
                                    .color(tokens::ON_SURFACE_VARIANT),
                            );
                        } else {
                            for r in &summary.revenues {
                                ui.label(
                                    RichText::new(format!("{}: {}", r.business, r.amount))
                                        .monospace()
                                        .size(11.0)
                                        .color(tokens::PRIMARY),
                                );
                            }
                        }
                    });

                cols[2].label(
                    RichText::new(format!("RÜCKGABEN NACH GRUND ({})", summary.total_returned))
                        .size(10.0)
                        .color(tokens::ON_SURFACE_VARIANT),
                );
                egui::ScrollArea::vertical()
                    .id_salt("gc_returns")
                    .max_height(88.0)
                    .show(&mut cols[2], |ui| {
                        if summary.returns.is_empty() {
                            ui.label(
                                RichText::new("keine Rückgaben")
                                    .size(11.0)
                                    .color(tokens::ON_SURFACE_VARIANT),
                            );
                        } else {
                            for r in &summary.returns {
                                let color = if r.safety_net {
                                    tokens::ERROR
                                } else {
                                    tokens::TERTIARY
                                };
                                ui.label(
                                    RichText::new(format!(
                                        "● {}: {}× {}",
                                        r.cause, r.qty, r.good_name
                                    ))
                                    .size(11.0)
                                    .color(color),
                                );
                            }
                        }
                    });

                cols[3].label(
                    RichText::new("VERZEHR · STROM · ERHALTUNG")
                        .size(10.0)
                        .color(tokens::ON_SURFACE_VARIANT),
                );
                egui::ScrollArea::vertical()
                    .id_salt("gc_other")
                    .max_height(88.0)
                    .show(&mut cols[3], |ui| {
                        if summary.consumed.is_empty() {
                            ui.label(
                                RichText::new("Verzehr: 0")
                                    .monospace()
                                    .size(11.0)
                                    .color(tokens::ON_SURFACE_VARIANT),
                            );
                        } else {
                            let list: Vec<String> = summary
                                .consumed
                                .iter()
                                .map(|c| format!("{}× {}", c.qty, c.good_name))
                                .collect();
                            ui.label(
                                RichText::new(format!("Verzehr: {}", list.join(", ")))
                                    .size(11.0)
                                    .color(tokens::SECONDARY),
                            );
                        }
                        if summary.total_created > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "Nachfüllen: {} Stk.",
                                    summary.total_created
                                ))
                                .monospace()
                                .size(11.0)
                                .color(tokens::ON_SURFACE_VARIANT),
                            );
                        }
                        if summary.total_departed > 0 {
                            ui.label(
                                RichText::new(format!("Abgänge: {} Stk.", summary.total_departed))
                                    .monospace()
                                    .size(11.0)
                                    .color(tokens::ON_SURFACE_VARIANT),
                            );
                        }
                        let suffix = if past_day { " (aktuell)" } else { "" };
                        if summary.conservation_gaps.is_empty() && summary.ownerless == 0 {
                            ui.label(
                                RichText::new(format!("● Waren-Erhaltung{suffix}: ok"))
                                    .size(11.0)
                                    .color(tokens::PRIMARY),
                            );
                        } else {
                            for (good, gap) in &summary.conservation_gaps {
                                ui.label(
                                    RichText::new(format!("⚠ Lücke {good}{suffix}: {gap}"))
                                        .size(11.0)
                                        .color(tokens::ERROR),
                                );
                            }
                            if summary.ownerless > 0 {
                                ui.label(
                                    RichText::new(format!(
                                        "⚠ {} ohne Eigentümer{suffix}",
                                        summary.ownerless
                                    ))
                                    .size(11.0)
                                    .color(tokens::ERROR),
                                );
                            }
                        }
                    });
            });
        });
}

fn draw_inventory_view(
    ui: &mut egui::Ui,
    overview: &InventoryOverview,
    unpaid_only: &mut bool,
) -> Option<AgentId> {
    let mut jump_to = None;
    let occupied_fridges = overview
        .objects
        .iter()
        .filter(|o| o.type_id == "fridge")
        .count();
    egui::Frame::new()
        .fill(tokens::SURFACE_LOW)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "POSTEN: {} · STÜCK: {} · BEWOHNER MIT WARE: {} · KÜHLSCHRÄNKE BELEGT: {}/{}",
                        overview.total_items,
                        overview.total_qty,
                        overview.agents.len(),
                        occupied_fridges,
                        overview.total_fridges
                    ))
                    .monospace()
                    .size(11.0),
                );
                if overview.unpaid_qty > 0 {
                    status_pill(
                        ui,
                        &format!(
                            "{} unbezahlt ({})",
                            overview.unpaid_qty, overview.unpaid_value
                        ),
                        tokens::TERTIARY,
                    );
                } else {
                    status_pill(ui, "nichts unbezahlt", tokens::PRIMARY);
                }
            });
        });
    ui.add_space(10.0);

    section_label(
        ui,
        &format!("Auslagenbestand je Betrieb · {}", overview.businesses.len()),
    );
    ui.add_space(4.0);
    if overview.businesses.is_empty() {
        ui.label(RichText::new("Keine Betriebe vorhanden.").color(tokens::ON_SURFACE_VARIANT));
    } else {
        for biz in &overview.businesses {
            egui::Frame::new()
                .fill(tokens::SURFACE_LOW)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(&biz.business).monospace().strong());
                        let stock_color = if biz.total_in_displays > 0 {
                            tokens::PRIMARY
                        } else {
                            tokens::ON_SURFACE_VARIANT
                        };
                        ui.label(
                            RichText::new(format!("· im Regal: {} Stk.", biz.total_in_displays))
                                .monospace()
                                .size(11.0)
                                .color(stock_color),
                        );
                        if biz.total_unpaid_carried > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "· ● unterwegs unbezahlt: {} Stk.",
                                    biz.total_unpaid_carried
                                ))
                                .monospace()
                                .size(11.0)
                                .color(tokens::TERTIARY),
                            );
                        }
                    });
                    if !biz.stock_by_good.is_empty() {
                        let summary: Vec<String> = biz
                            .stock_by_good
                            .iter()
                            .map(|(g, q)| format!("{q}× {g}"))
                            .collect();
                        ui.label(
                            RichText::new(format!("Bestand: {}", summary.join(", ")))
                                .size(11.0)
                                .color(tokens::ON_SURFACE),
                        );
                    }
                    if !biz.unpaid_carried_by_good.is_empty() {
                        let summary: Vec<String> = biz
                            .unpaid_carried_by_good
                            .iter()
                            .map(|(g, q)| format!("{q}× {g}"))
                            .collect();
                        ui.label(
                            RichText::new(format!("Unbezahlt in Taschen: {}", summary.join(", ")))
                                .size(11.0)
                                .color(tokens::TERTIARY),
                        );
                    }
                    ui.add_space(4.0);
                    egui::Grid::new(("biz_displays", &biz.business))
                        .num_columns(3)
                        .spacing([16.0, 2.0])
                        .show(ui, |ui| {
                            for d in &biz.displays {
                                ui.label(
                                    RichText::new(format!("{} ({})", d.type_name, d.key))
                                        .monospace()
                                        .size(11.0),
                                );
                                ui.label(
                                    RichText::new(&d.place)
                                        .monospace()
                                        .size(11.0)
                                        .color(tokens::ON_SURFACE_VARIANT),
                                );
                                if d.items.is_empty() {
                                    ui.label(
                                        RichText::new("leer (Nachfüllen bei Bedarf)")
                                            .size(11.0)
                                            .color(tokens::ON_SURFACE_VARIANT),
                                    );
                                } else {
                                    let text: Vec<String> = d
                                        .items
                                        .iter()
                                        .map(|i| format!("{}× {}", i.qty, i.good_name))
                                        .collect();
                                    ui.label(
                                        RichText::new(text.join(", "))
                                            .size(11.0)
                                            .color(tokens::PRIMARY),
                                    );
                                }
                                ui.end_row();
                            }
                        });
                });
            ui.add_space(4.0);
        }
    }
    ui.add_space(8.0);

    ui.horizontal(|ui| {
        section_label(
            ui,
            &format!("Bewohner-Inventare (Taschen) · {}", overview.agents.len()),
        );
        ui.add_space(12.0);
        ui.checkbox(unpaid_only, "nur unbezahlte Ware");
    });
    ui.add_space(4.0);
    let shown_agents: Vec<&views::AgentInventory> = overview
        .agents
        .iter()
        .filter(|a| !*unpaid_only || a.unpaid_qty > 0)
        .collect();
    if shown_agents.is_empty() {
        ui.label(
            RichText::new("Keine Bewohner tragen passende Ware.").color(tokens::ON_SURFACE_VARIANT),
        );
    } else {
        for a in shown_agents {
            let mut frame = egui::Frame::new()
                .fill(tokens::SURFACE_LOW)
                .inner_margin(egui::Margin::symmetric(10, 6));
            if a.unpaid_qty > 0 {
                frame = frame.stroke(Stroke::new(1.0, tokens::TERTIARY));
            }
            frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(RichText::new(&a.name).strong())
                        .on_hover_text("Bewohner im Detail anzeigen")
                        .clicked()
                    {
                        jump_to = Some(a.agent);
                    }
                    ui.label(
                        RichText::new(format!("{} · {} · {}", a.role_name, a.place, a.task))
                            .size(11.0)
                            .color(tokens::ON_SURFACE_VARIANT),
                    );
                    if a.unpaid_qty > 0 {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            status_pill(
                                ui,
                                &format!("{} unbezahlt · {}", a.unpaid_qty, a.unpaid_value),
                                tokens::TERTIARY,
                            );
                        });
                    }
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for item in &a.items {
                        draw_bag_chip(ui, item);
                    }
                });
            });
            ui.add_space(4.0);
        }
    }
    ui.add_space(8.0);

    section_label(
        ui,
        &format!(
            "Objekt-Inventare · {} belegt ({} Kühlschränke)",
            overview.objects.len(),
            overview.total_fridges
        ),
    );
    ui.add_space(4.0);
    if overview.objects.is_empty() {
        ui.label(
            RichText::new("Keine Vorräte in Kühlschränken oder sonstigen Objekten.")
                .color(tokens::ON_SURFACE_VARIANT),
        );
    } else {
        egui::Frame::new()
            .fill(tokens::SURFACE_LOW)
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::Grid::new("object_inventories")
                    .num_columns(3)
                    .spacing([16.0, 4.0])
                    .show(ui, |ui| {
                        for obj in &overview.objects {
                            ui.label(
                                RichText::new(format!("{} ({})", obj.type_name, obj.key))
                                    .monospace()
                                    .size(11.0),
                            );
                            ui.label(
                                RichText::new(&obj.place)
                                    .monospace()
                                    .size(11.0)
                                    .color(tokens::ON_SURFACE_VARIANT),
                            );
                            let parts: Vec<String> = obj
                                .items
                                .iter()
                                .map(|i| format!("{}× {} ({})", i.qty, i.good_name, i.owner))
                                .collect();
                            ui.label(RichText::new(parts.join(", ")).size(11.0));
                            ui.end_row();
                        }
                    });
            });
    }
    ui.add_space(8.0);

    section_label(ui, &format!("Alle Posten · {}", overview.all_items.len()));
    ui.add_space(4.0);
    if overview.all_items.is_empty() {
        ui.label(RichText::new("Keine Posten im Viertel.").color(tokens::ON_SURFACE_VARIANT));
    } else {
        egui::ScrollArea::horizontal()
            .id_salt("all_items_scroll")
            .show(ui, |ui| {
                egui::Grid::new("all_items_grid")
                    .num_columns(7)
                    .spacing([14.0, 4.0])
                    .show(ui, |ui| {
                        let head = |ui: &mut egui::Ui, t: &str| {
                            ui.label(
                                RichText::new(t.to_uppercase())
                                    .size(10.0)
                                    .color(tokens::ON_SURFACE_VARIANT),
                            );
                        };
                        for h in [
                            "Posten",
                            "Ware",
                            "Menge",
                            "Wert",
                            "Status",
                            "Eigentümer",
                            "Ort / Herkunft",
                        ] {
                            head(ui, h);
                        }
                        ui.end_row();
                        for item in &overview.all_items {
                            let is_unpaid = item.unpaid.is_some();
                            let color = if is_unpaid {
                                tokens::TERTIARY
                            } else {
                                tokens::ON_SURFACE
                            };
                            ui.label(RichText::new(item.id.to_string()).monospace().color(color));
                            ui.label(
                                RichText::new(format!("{} ({})", item.good_name, item.good))
                                    .color(color),
                            );
                            ui.label(RichText::new(item.qty.to_string()).monospace().color(color));
                            ui.label(
                                RichText::new(item.total_price.to_string())
                                    .monospace()
                                    .color(color),
                            );
                            if let Some(src) = &item.unpaid {
                                ui.label(
                                    RichText::new("● UNBEZAHLT")
                                        .size(11.0)
                                        .color(tokens::TERTIARY),
                                );
                                ui.label(RichText::new(&item.owner).monospace().color(color));
                                ui.label(
                                    RichText::new(format!(
                                        "{} · aus {}",
                                        item.location, src.display_name
                                    ))
                                    .size(11.0)
                                    .color(tokens::TERTIARY),
                                );
                            } else {
                                ui.label(
                                    RichText::new(item.status_label)
                                        .size(11.0)
                                        .color(tokens::ON_SURFACE_VARIANT),
                                );
                                ui.label(RichText::new(&item.owner).monospace());
                                ui.label(RichText::new(&item.location).size(11.0));
                            }
                            ui.end_row();
                        }
                    });
            });
    }
    jump_to
}

fn combo(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut Option<String>,
    options: &[String],
    name: impl Fn(&str) -> String,
) {
    let text = value.as_deref().map_or("alle".into(), &name);
    egui::ComboBox::from_id_salt(id)
        .selected_text(text)
        .width(160.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(value, None, "alle");
            for option in options {
                ui.selectable_value(value, Some(option.clone()), name(option));
            }
        });
}

// ---------------------------------------------------------------------------
// Zeichnen
// ---------------------------------------------------------------------------

const ROW_HEIGHT: f32 = 22.0;

fn minute_x(rect: Rect, minute: f32) -> f32 {
    rect.left() + rect.width() * minute / 1440.0
}

fn x_to_minute(rect: Rect, x: f32) -> f32 {
    if rect.width() <= 0.0 {
        return 0.0;
    }
    ((x - rect.left()) / rect.width() * 1440.0).clamp(0.0, 1440.0)
}

#[allow(clippy::too_many_arguments)]
fn draw_gantt(
    ui: &mut egui::Ui,
    sim: &SimWorld,
    plan: &[GanttBar],
    tasks: &[GanttBar],
    task_history: &[city_monitor::history::TaskBar],
    day: u64,
    now: SimTime,
    highlight: Option<SimTime>,
    selected_task: Option<usize>,
) -> Option<usize> {
    let width = ui.available_width();
    let (response, painter) =
        ui.allocate_painter(vec2(width, ROW_HEIGHT * 2.0 + 22.0), Sense::click());
    let rect = response.rect;
    painter.rect_filled(rect, CornerRadius::ZERO, tokens::SURFACE_LOWEST);
    let plan_row = Rect::from_min_size(rect.min, vec2(width, ROW_HEIGHT));
    let task_row = Rect::from_min_size(
        rect.min + vec2(0.0, ROW_HEIGHT + 4.0),
        vec2(width, ROW_HEIGHT),
    );
    let font = FontId::monospace(10.0);

    let mut hovered = None;
    let pointer = response.hover_pos();
    // Abbruchmarken zuletzt zeichnen, damit kurze Wartephasen davor sie
    // nicht überdecken.
    let draw_bar = |bar: &GanttBar, row: Rect| -> bool {
        let (fill, text, thin) = bar_style(bar.kind);
        let x0 = minute_x(row, bar.start_minute);
        let x1 = minute_x(row, bar.end_minute).max(x0 + 1.5);
        let inset = if thin { ROW_HEIGHT * 0.35 } else { 1.0 };
        let r = Rect::from_min_max(pos2(x0, row.top() + inset), pos2(x1, row.bottom() - inset));
        painter.rect_filled(r, CornerRadius::same(1), fill);
        if bar.task.is_some() && bar.task == selected_task {
            painter.rect_stroke(
                r,
                CornerRadius::same(1),
                Stroke::new(1.5, tokens::PRIMARY),
                StrokeKind::Inside,
            );
        }
        if r.width() > 40.0 && !thin {
            painter.with_clip_rect(r).text(
                r.left_center() + vec2(4.0, 0.0),
                Align2::LEFT_CENTER,
                &bar.label,
                font.clone(),
                text,
            );
        }
        pointer.is_some_and(|p| r.expand2(vec2(0.0, inset)).contains(p))
    };
    for bar in plan {
        if draw_bar(bar, plan_row) {
            hovered = Some(bar);
        }
    }
    for bar in tasks.iter().filter(|b| b.kind != BarKind::Aborted) {
        if draw_bar(bar, task_row) {
            hovered = Some(bar);
        }
    }
    for bar in tasks.iter().filter(|b| b.kind == BarKind::Aborted) {
        if draw_bar(bar, task_row) {
            hovered = Some(bar);
        }
    }
    // Stundenraster als Beschriftung, keine Linien.
    for hour in (0..=24).step_by(3) {
        let x = minute_x(rect, hour as f32 * 60.0);
        painter.text(
            pos2(x.min(rect.right() - 12.0), rect.bottom() - 2.0),
            Align2::LEFT_BOTTOM,
            format!("{hour:02}"),
            font.clone(),
            tokens::ON_SURFACE_VARIANT,
        );
    }
    let mark = |t: SimTime, color: Color32| {
        if t.day() == day {
            let x = minute_x(rect, (t.tick_of_day() / SimTime::TICKS_PER_MINUTE) as f32);
            painter.line_segment(
                [pos2(x, rect.top()), pos2(x, task_row.bottom())],
                Stroke::new(1.5, color),
            );
        }
    };
    mark(now, tokens::SECONDARY);
    if let Some(at) = highlight {
        mark(at, tokens::PRIMARY);
    }
    let clicked_task = if response.clicked() {
        hovered.and_then(|bar| bar.task)
    } else {
        None
    };
    if let Some(bar) = hovered {
        let tip = match bar.task.and_then(|idx| task_history.get(idx)) {
            Some(task) => views::task_tooltip(task, sim, now),
            None => format!(
                "{}  {:02}:{:02}–{:02}:{:02}",
                bar.label,
                bar.start_minute as u32 / 60,
                bar.start_minute as u32 % 60,
                bar.end_minute as u32 / 60,
                bar.end_minute as u32 % 60
            ),
        };
        response.on_hover_text(tip);
    }
    clicked_task
}

fn draw_gantt_legend(ui: &mut egui::Ui) {
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for (kind, label) in [
            (BarKind::Travel, "Weg"),
            (BarKind::Interaction, "Interaktion"),
            (BarKind::Running, "Läuft"),
            (BarKind::Queued, "in der Schlange"),
            (BarKind::AwaitingPartners, "wartet"),
            (BarKind::Aborted, "Abbruch"),
        ] {
            let (fill, _, _) = bar_style(kind);
            let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
            ui.painter().rect_filled(rect, CornerRadius::same(1), fill);
            ui.label(
                RichText::new(label)
                    .size(10.0)
                    .color(tokens::ON_SURFACE_VARIANT),
            );
            ui.add_space(8.0);
        }
    });
}

/// Füllung, Textfarbe und „dünn“ je Balkenart. Akzente nur mit Bedeutung:
/// Abbruch rot (mit Text „ABBR.“), laufend grün, in der Schlange bernstein,
/// wartet auf Mitakteur cyan, sonst Flächentöne.
fn bar_style(kind: BarKind) -> (Color32, Color32, bool) {
    match kind {
        BarKind::Plan(_, BlockHardness::Hard) => {
            (tokens::SURFACE_HIGHEST, tokens::ON_SURFACE, false)
        }
        BarKind::Plan(_, BlockHardness::Soft) => (tokens::SURFACE_HIGH, tokens::ON_SURFACE, false),
        BarKind::Plan(_, BlockHardness::Open) => {
            (tokens::SURFACE_CONTAINER, tokens::ON_SURFACE_VARIANT, false)
        }
        BarKind::Travel => (tokens::ON_SURFACE_VARIANT, tokens::ON_SURFACE, true),
        BarKind::Interaction => (tokens::SURFACE_HIGHEST, tokens::ON_SURFACE, false),
        BarKind::Queued => (
            Color32::from_rgb(0x99, 0x52, 0x00),
            tokens::ON_SURFACE,
            false,
        ),
        BarKind::AwaitingPartners => (
            Color32::from_rgb(0x00, 0x60, 0x73),
            tokens::ON_SURFACE,
            false,
        ),
        BarKind::Running => (tokens::PRIMARY_CONTAINER, tokens::ON_SURFACE, false),
        BarKind::Aborted => (tokens::ERROR, tokens::SURFACE_LOWEST, false),
    }
}

/// Bedürfnisse als schmale Linien auf derselben Zeitachse wie der Gantt:
/// Hilfslinie bei der kritischen Schwelle, Zeitmarken für `now` und gewählte
/// Entscheidung sowie Hover-Ablesung.
fn draw_needs(
    ui: &mut egui::Ui,
    agent: &AgentHistory,
    day: u64,
    now: SimTime,
    live: Option<&std::collections::BTreeMap<String, f32>>,
    highlight: Option<SimTime>,
) {
    let series = views::need_series_with_live(&agent.needs, day, now, live);
    if series.is_empty() {
        ui.label(RichText::new("noch keine Werte").color(tokens::ON_SURFACE_VARIANT));
        return;
    }
    let width = ui.available_width();
    let font = FontId::monospace(10.0);
    let threshold_band = Color32::from_rgba_unmultiplied(
        tokens::ERROR.r(),
        tokens::ERROR.g(),
        tokens::ERROR.b(),
        22,
    );
    let threshold_line = Color32::from_rgba_unmultiplied(
        tokens::ERROR.r(),
        tokens::ERROR.g(),
        tokens::ERROR.b(),
        120,
    );
    for (need, points) in series {
        let last = points.last().map_or(0.0, |p| p.1);
        let min = points.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
        let (response, painter) = ui.allocate_painter(vec2(width, 28.0), Sense::hover());
        let rect = response.rect;
        painter.rect_filled(rect, CornerRadius::ZERO, tokens::SURFACE_LOWEST);
        let y = |v: f32| rect.bottom() - rect.height() * v.clamp(0.0, 100.0) / 100.0;

        // Kritische Zone und Hilfslinie bei `CRITICAL_NEED` (Spec #16).
        let y_crit = y(CRITICAL_NEED);
        painter.rect_filled(
            Rect::from_min_max(pos2(rect.left(), y_crit), rect.right_bottom()),
            CornerRadius::ZERO,
            threshold_band,
        );
        painter.line_segment(
            [pos2(rect.left(), y_crit), pos2(rect.right(), y_crit)],
            Stroke::new(1.0, threshold_line),
        );

        // Zeitmarken synchron zum Gantt.
        let mark = |t: SimTime, color: Color32| {
            if t.day() == day {
                let x = minute_x(rect, (t.tick_of_day() / SimTime::TICKS_PER_MINUTE) as f32);
                painter.line_segment(
                    [pos2(x, rect.top()), pos2(x, rect.bottom())],
                    Stroke::new(1.0, color),
                );
            }
        };
        mark(now, tokens::SECONDARY);
        if let Some(at) = highlight {
            mark(at, tokens::PRIMARY);
        }

        if points.len() == 1 {
            let (m, v) = points[0];
            let color = if v < CRITICAL_NEED {
                tokens::ERROR
            } else {
                tokens::SECONDARY
            };
            painter.circle_filled(pos2(minute_x(rect, m), y(v)), 2.5, color);
        } else {
            for pair in points.windows(2) {
                let [(m0, v0), (m1, v1)] = [pair[0], pair[1]];
                let color = if v0.min(v1) < CRITICAL_NEED {
                    tokens::ERROR
                } else {
                    tokens::SECONDARY
                };
                painter.line_segment(
                    [
                        pos2(minute_x(rect, m0), y(v0)),
                        pos2(minute_x(rect, m1), y(v1)),
                    ],
                    Stroke::new(1.5, color),
                );
            }
        }
        // Beschriftung auf eigener Fläche, damit die Linie sie nicht kreuzt.
        let galley = painter.layout_no_wrap(
            need.to_uppercase(),
            font.clone(),
            tokens::ON_SURFACE_VARIANT,
        );
        let label = Rect::from_min_size(rect.left_top(), galley.size() + vec2(6.0, 2.0));
        painter.rect_filled(label, CornerRadius::ZERO, tokens::SURFACE);
        painter.galley(
            label.min + vec2(3.0, 1.0),
            galley,
            tokens::ON_SURFACE_VARIANT,
        );
        let critical = last < CRITICAL_NEED;
        let (text, color) = if critical {
            (format!("⚠ {last:.1}  MIN {min:.1}"), tokens::ERROR)
        } else {
            (format!("{last:.1}  MIN {min:.1}"), tokens::ON_SURFACE)
        };
        painter.text(
            rect.right_top() + vec2(-2.0, 1.0),
            Align2::RIGHT_TOP,
            text,
            font.clone(),
            color,
        );
        if let Some(pos) = response.hover_pos() {
            let minute = x_to_minute(rect, pos.x);
            if let Some((m, v)) = views::interpolate_need(&points, minute) {
                let cx = minute_x(rect, m);
                painter.line_segment(
                    [pos2(cx, rect.top()), pos2(cx, rect.bottom())],
                    Stroke::new(1.0, tokens::ON_SURFACE_VARIANT),
                );
                painter.circle_filled(pos2(cx, y(v)), 2.5, tokens::ON_SURFACE);
                let total_min = m.round() as u32;
                let warn = if v < CRITICAL_NEED {
                    " · ⚠ KRITISCH"
                } else {
                    ""
                };
                response.on_hover_text(format!(
                    "{} um {:02}:{:02}: {:.1}{warn}",
                    need,
                    total_min / 60,
                    total_min % 60,
                    v
                ));
            }
        }
        ui.add_space(3.0);
    }
}

fn draw_candidates(ui: &mut egui::Ui, rows: &[CandidateRow], roll: Option<f64>) {
    if rows.is_empty() {
        ui.label(
            RichText::new("Keine Kandidaten bewertet (Leerlauf).")
                .color(tokens::ON_SURFACE_VARIANT),
        );
        return;
    }
    let need_ids: Vec<String> = {
        let mut ids: Vec<String> = rows
            .iter()
            .flat_map(|r| r.needs.iter().map(|n| n.need.clone()))
            .collect();
        ids.sort();
        ids.dedup();
        ids
    };
    egui::ScrollArea::horizontal().id_salt("candidates").show(ui, |ui| {
        egui::Grid::new("candidate_table")
            .num_columns(15 + need_ids.len())
            .spacing([14.0, 4.0])
            .show(ui, |ui| {
                let head = |ui: &mut egui::Ui, t: &str| {
                    ui.label(
                        RichText::new(t.to_uppercase())
                            .size(10.0)
                            .color(tokens::ON_SURFACE_VARIANT),
                    );
                };
                for h in ["#", "Interaktion", "Objekt", "Ort"] {
                    head(ui, h);
                }
                for need in &need_ids {
                    head(ui, need);
                }
                for h in [
                    "Pflicht", "Weg", "Plan −", "Plan +", "Vorliebe", "Geld −", "Malus −",
                    "Ereignis +", "Status +", "Summe", "Anteil",
                ] {
                    head(ui, h);
                }
                ui.end_row();
                for row in rows {
                    let color = if row.chosen {
                        tokens::PRIMARY
                    } else {
                        tokens::ON_SURFACE
                    };
                    let mark = if row.chosen { "▶" } else { " " };
                    ui.label(
                        RichText::new(format!("{mark}{}", row.rank))
                            .monospace()
                            .color(color),
                    );
                    ui.label(RichText::new(&row.interaction).color(color));
                    let label = ui.label(RichText::new(&row.object).monospace());
                    if let Some(id) = row.object_id {
                        label.on_hover_text(format!("{} · {id}", row.object));
                    }
                    ui.label(format!("{} ({})", row.place, row.tier));
                    for need in &need_ids {
                        match row.needs.iter().find(|n| &n.need == need) {
                            Some(n) => {
                                ui.label(RichText::new(format!("{:6.1}", n.score)).monospace())
                                    .on_hover_text(format!(
                                        "Wert {:.1} · Gewicht {:.2} · Dringlichkeit {:.2} · Gewinn {:.1}",
                                        n.value, n.weight, n.urgency, n.gain
                                    ));
                            }
                            None => {
                                ui.label("");
                            }
                        }
                    }
                    num(ui, row.duty);
                    ui.label(
                        RichText::new(format!(
                            "−{:.1} ({} min)",
                            row.route_cost, row.route_minutes
                        ))
                        .monospace(),
                    );
                    num(ui, -row.plan_penalty);
                    num(ui, row.plan_bonus);
                    num(ui, row.preference);
                    num(ui, -row.money_cost);
                    num(ui, -row.abort_penalty);
                    num(ui, row.event_bonus);
                    num(ui, row.status_bonus);
                    ui.label(
                        RichText::new(format!("{:7.1}", row.total))
                            .monospace()
                            .strong()
                            .color(color),
                    );
                    if row.in_pool() {
                        let share_text = format!("{:5.1} %", row.share * 100.0);
                        let tip = match roll {
                            Some(r) => {
                                let hit = if row.contains_roll(r) {
                                    " · Treffer ✓"
                                } else {
                                    ""
                                };
                                format!(
                                    "Auswahlbereich [{:.3}, {:.3}) · Wurf {:.3}{hit}",
                                    row.share_start, row.share_end, r
                                )
                            }
                            None => format!(
                                "Auswahlbereich [{:.3}, {:.3})",
                                row.share_start, row.share_end
                            ),
                        };
                        ui.label(RichText::new(share_text).monospace().color(color))
                            .on_hover_text(tip);
                    } else {
                        ui.label(
                            RichText::new("  ·")
                                .monospace()
                                .color(tokens::ON_SURFACE_VARIANT),
                        )
                        .on_hover_text("außerhalb des gewichteten Auswahlpools");
                    }
                    ui.end_row();
                }
            });
    });
}

fn num(ui: &mut egui::Ui, value: f32) {
    let text = if value == 0.0 {
        "·".to_owned()
    } else {
        format!("{value:6.1}")
    };
    ui.label(RichText::new(text).monospace());
}

fn next_arg(args: &mut impl Iterator<Item = String>, flag: &str) -> String {
    args.next().unwrap_or_else(|| {
        eprintln!("{flag} erwartet einen Wert");
        std::process::exit(2);
    })
}

fn main() -> eframe::Result {
    let mut args = std::env::args().skip(1);
    let mut scenario_path = None;
    let mut start = Start::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--scenario" => scenario_path = Some(next_arg(&mut args, "--scenario")),
            "--day" => {
                let text = next_arg(&mut args, "--day");
                let day: u64 = text.parse().unwrap_or_else(|_| {
                    eprintln!("--day erwartet eine positive Ganzzahl, nicht `{text}`");
                    std::process::exit(2);
                });
                if day == 0 {
                    eprintln!("--day ist 1-basiert (>= 1)");
                    std::process::exit(2);
                }
                start.day = Some(day);
            }
            "--at" => {
                let text = next_arg(&mut args, "--at");
                start.at = Some(views::parse_clock(&text).unwrap_or_else(|| {
                    eprintln!("--at erwartet HH:MM, nicht `{text}`");
                    std::process::exit(2);
                }));
            }
            "--search" => start.search = Some(next_arg(&mut args, "--search")),
            "--tab" => {
                let text = next_arg(&mut args, "--tab");
                start.tab = Some(parse_tab(&text).unwrap_or_else(|e| {
                    eprintln!("{e}");
                    std::process::exit(2);
                }));
            }
            "--unit" => start.unit = Some(next_arg(&mut args, "--unit")),
            "-h" | "--help" => {
                let tabs = Tab::ALL.map(|(_, name)| name).join("|");
                println!(
                    "city_monitor [--scenario DATEI] [--day TAG] [--at HH:MM] [--search NAME]\n\
                     \x20            [--tab {tabs}]\n\
                     \x20            [--unit SCHLÜSSEL]   (z. B. mini/c_flat_1, öffnet die Gebäude)"
                );
                return Ok(());
            }
            other => {
                eprintln!("unbekannte Option: {other}");
                std::process::exit(2);
            }
        }
    }
    let mut registry = Registry::load_dir("content").unwrap_or_else(|e| {
        eprintln!("Content-Fehler: {e}\n(city_monitor im Repository-Wurzelverzeichnis starten)");
        std::process::exit(2);
    });
    let scenario = match scenario_path {
        Some(path) => ScenarioDef::load(&path).unwrap_or_else(|e| {
            eprintln!("Szenario-Fehler: {e}");
            std::process::exit(2);
        }),
        None => ScenarioDef::ad_hoc("mini", 1, 1),
    };
    if let Err(e) = scenario.apply(&mut registry) {
        eprintln!("Szenario-Fehler: {e}");
        std::process::exit(2);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size(Vec2::new(1400.0, 900.0)),
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| {
            apply_spectrum(&cc.egui_ctx);
            Ok(Box::new(App::new(registry, &scenario, start)))
        }),
    )
}
