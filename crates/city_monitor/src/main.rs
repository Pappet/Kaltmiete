//! Viertel-Monitor – Simulation beobachten, verstehen, debuggen (Phase 1,
//! Issue #16; Spezifikation als Kommentar im Issue).
//!
//! ```text
//! cargo run -p city_monitor                                   # Mini-Viertel, Seed 1
//! cargo run -p city_monitor -- --scenario scenarios/mini_7_tage.ron
//! cargo run -p city_monitor -- --at 07:30 --search bäcker   # vorspulen, Bewohner wählen
//! ```
//!
//! Die Simulation läuft eingebettet; die Live-Kopplung an das Spiel folgt ab
//! Phase 4. Aufzeichnung und Datenaufbereitung liegen testbar in der
//! Bibliothek (`city_monitor::history`, `city_monitor::views`), hier steht nur
//! das Zeichnen.

use city_content::{Registry, ScenarioDef};
use city_core::{AgentId, SimTime};
use city_monitor::history::{AgentHistory, History};
use city_monitor::views::{
    self, AgentFilter, AgentRow, BarKind, CRITICAL_NEED, CandidateRow, GanttBar, clock,
};
use city_sim::{BlockHardness, SimWorld};
use city_tools_common::{apply_spectrum, section_label, status_pill, studio_header, tokens};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke, Vec2, pos2, vec2,
};

const TITLE: &str = "Viertel-Monitor";

/// Startzustand von der Kommandozeile: vorspulen und Bewohner wählen.
#[derive(Default)]
struct Start {
    at: Option<(u64, u64)>,
    search: Option<String>,
}

struct App {
    registry: Registry,
    sim: SimWorld,
    history: History,
    seed: u64,
    running: bool,
    /// Spielminuten pro Bildschirmframe.
    minutes_per_frame: u64,
    jump_text: String,
    jump_error: bool,
    filter: AgentFilter,
    rows: Vec<AgentRow>,
    selected: Option<AgentId>,
    /// Angezeigter Spieltag (0-basiert); `None` folgt der Spielzeit.
    day: Option<u64>,
    /// Ausgewählte Entscheidung (Index in der Historie des Agenten).
    decision: Option<usize>,
}

impl App {
    fn new(registry: Registry, scenario: &ScenarioDef, start: Start) -> Self {
        let mut sim = SimWorld::new(scenario.seed, &registry);
        for district in scenario.districts() {
            if let Err(e) = sim.populate_district(&registry, &district) {
                eprintln!("Viertel `{district}`: {e}");
                std::process::exit(2);
            }
        }
        let history = History::start(&mut sim);
        let rows = views::agent_rows(&sim, &registry);
        let selected = rows.first().map(|r| r.id);
        let mut app = Self {
            registry,
            sim,
            history,
            seed: scenario.seed,
            running: false,
            minutes_per_frame: 5,
            jump_text: "07:00".into(),
            jump_error: false,
            filter: AgentFilter::default(),
            rows,
            selected,
            day: None,
            decision: None,
        };
        if let Some((h, m)) = start.at {
            app.advance_to(views::next_occurrence(app.sim.now(), h, m));
        }
        if let Some(text) = start.search {
            app.filter.text = text;
            app.selected = app
                .rows
                .iter()
                .find(|r| app.filter.matches(r))
                .map(|r| r.id)
                .or(app.selected);
        }
        app
    }

    fn advance_to(&mut self, target: SimTime) {
        self.history.advance(&mut self.sim, target);
        self.rows = views::agent_rows(&self.sim, &self.registry);
    }

    fn shown_day(&self) -> u64 {
        self.day.unwrap_or_else(|| self.sim.now().day())
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.running {
            let target = self.sim.now() + self.minutes_per_frame * SimTime::TICKS_PER_MINUTE;
            self.advance_to(target);
            ui.ctx().request_repaint();
        }

        egui::Panel::top("header").show(ui, |ui| self.header(ui));
        egui::Panel::left("agents")
            .default_size(320.0)
            .resizable(true)
            .show(ui, |ui| self.agent_list(ui));
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("detail")
                .show(ui, |ui| self.detail(ui));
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
            let (label, color) = if self.running {
                ("Läuft", tokens::PRIMARY)
            } else {
                ("Pausiert", tokens::TERTIARY)
            };
            status_pill(ui, label, color);
            ui.add_space(8.0);
            ui.label(
                RichText::new(self.sim.now().to_string())
                    .monospace()
                    .size(15.0),
            );
            // Aktionen: Ghost-Buttons links, Start/Pause ganz rechts.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if self.running { "PAUSE" } else { "START" };
                if ui
                    .add(
                        egui::Button::new(RichText::new(label).strong())
                            .fill(tokens::PRIMARY_CONTAINER),
                    )
                    .clicked()
                {
                    self.running = !self.running;
                }
                if ui.button("+1 MIN").clicked() {
                    self.running = false;
                    let target = self.sim.now() + SimTime::TICKS_PER_MINUTE;
                    self.advance_to(target);
                }
                if ui.button("SPRINGEN").clicked() {
                    match views::parse_clock(&self.jump_text) {
                        Some((h, m)) => {
                            self.jump_error = false;
                            self.running = false;
                            let target = views::next_occurrence(self.sim.now(), h, m);
                            self.advance_to(target);
                        }
                        None => self.jump_error = true,
                    }
                }
                let edit = egui::TextEdit::singleline(&mut self.jump_text)
                    .desired_width(64.0)
                    .font(egui::TextStyle::Monospace);
                ui.add(edit)
                    .on_hover_text("Uhrzeit HH:MM, nächstes Vorkommen");
                if self.jump_error {
                    ui.label(RichText::new("HH:MM?").color(tokens::ERROR).size(11.0));
                }
                ui.add(
                    egui::Slider::new(&mut self.minutes_per_frame, 1..=120).text("SPIELMIN./FRAME"),
                );
            });
        });
        ui.add_space(6.0);
    }

    // -----------------------------------------------------------------------
    // Agentenliste
    // -----------------------------------------------------------------------

    fn agent_list(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        section_label(ui, &format!("Bewohner · Seed {}", self.seed));
        ui.add_space(4.0);
        let roles = views::filter_options(self.rows.iter().map(|r| r.role.as_ref()));
        let buildings = views::filter_options(self.rows.iter().map(|r| r.building.as_ref()));
        egui::Grid::new("filters").num_columns(2).show(ui, |ui| {
            ui.label("Rolle");
            combo(ui, "role", &mut self.filter.role, &roles, |id| {
                self.registry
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
            ui.label("Suche");
            ui.add(
                egui::TextEdit::singleline(&mut self.filter.text)
                    .hint_text("Name, Rolle oder Task")
                    .desired_width(160.0),
            );
            ui.end_row();
        });
        ui.checkbox(
            &mut self.filter.critical_only,
            format!("nur Bedürfnis kritisch (< {CRITICAL_NEED:.0})"),
        );
        ui.add_space(6.0);
        let shown: Vec<&AgentRow> = self
            .rows
            .iter()
            .filter(|r| self.filter.matches(r))
            .collect();
        ui.label(
            RichText::new(format!("{} von {}", shown.len(), self.rows.len()))
                .monospace()
                .color(tokens::ON_SURFACE_VARIANT),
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
                    let response = egui::Frame::new()
                        .fill(fill)
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&row.name).strong());
                                ui.label(
                                    RichText::new(&row.role_name)
                                        .size(11.0)
                                        .color(tokens::ON_SURFACE_VARIANT),
                                );
                            });
                            ui.label(RichText::new(&row.task).monospace().size(11.0));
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
            self.selected = Some(id);
            self.decision = None;
        }
    }

    // -----------------------------------------------------------------------
    // Detail: Gantt, Bedürfnisse, Entscheidungen
    // -----------------------------------------------------------------------

    fn detail(&mut self, ui: &mut egui::Ui) {
        let Some(id) = self.selected else {
            ui.label("Kein Bewohner ausgewählt.");
            return;
        };
        let Some(row) = self.rows.iter().find(|r| r.id == id).cloned() else {
            return;
        };
        let day = self.shown_day();
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&row.name).size(20.0).strong());
            ui.label(
                RichText::new(format!("{} · {} · {}", row.role_name, row.place, id))
                    .color(tokens::ON_SURFACE_VARIANT),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let following = self.day.is_none();
                if ui.selectable_label(following, "HEUTE").clicked() {
                    self.day = None;
                    self.decision = None;
                }
                if ui.button("▶").clicked() && day < self.sim.now().day() {
                    self.day = Some(day + 1);
                    self.decision = None;
                }
                ui.label(RichText::new(format!("TAG {}", day + 1)).monospace());
                if ui.button("◀").clicked() && day > 0 {
                    self.day = Some(day - 1);
                    self.decision = None;
                }
            });
        });
        ui.add_space(10.0);

        let Some(agent) = self.history.agents.get(&id) else {
            return;
        };
        section_label(ui, "Tagesablauf · Plan oben, Tasks unten");
        let gantt = views::gantt_day(agent.plans.get(&day), &agent.tasks, day, self.sim.now());
        let from = SimTime::at(day, 0, 0);
        let to = SimTime::at(day + 1, 0, 0);
        let today: Vec<usize> = (0..agent.decisions.len())
            .filter(|&i| (from..to).contains(&agent.decisions[i].at))
            .collect();
        // Ohne Auswahl zeigt die Tabelle die letzte Entscheidung des Tages.
        let shown = self
            .decision
            .filter(|i| today.contains(i))
            .or(today.last().copied());
        let highlight = shown.map(|i| agent.decisions[i].at);
        draw_gantt(
            ui,
            &gantt.plan,
            &gantt.tasks,
            day,
            self.sim.now(),
            highlight,
        );
        ui.add_space(12.0);

        section_label(ui, "Bedürfnisse");
        draw_needs(ui, agent, day);
        ui.add_space(12.0);

        section_label(ui, "Entscheidungsprotokoll");
        if agent.lost_decisions {
            ui.label(
                RichText::new("⚠ Lücke: Ringpuffer übergelaufen, Tempo verringern")
                    .color(tokens::TERTIARY),
            );
        }
        let mut picked = None;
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
                            if ui
                                .selectable_label(selected, RichText::new(clock(d.at)).monospace())
                                .clicked()
                            {
                                picked = Some(i);
                            }
                            ui.label(views::trigger_name(d.trigger));
                            ui.label(
                                d.block
                                    .map(|(k, h)| {
                                        format!(
                                            "{} · {}",
                                            views::block_name(k),
                                            views::hardness_name(h)
                                        )
                                    })
                                    .unwrap_or_else(|| "kein Plan".into()),
                            );
                            ui.label(views::outcome_text(d));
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
                    "Kandidaten um {} · {} bewertet · Zufallswurf {}",
                    clock(d.at),
                    d.considered,
                    d.roll.map_or("–".into(), |r| format!("{r:.3}"))
                ),
            );
            let rows = views::candidate_rows(
                d,
                |o| views::object_name(&self.sim, o),
                |p| views::place_name(&self.sim, p),
            );
            draw_candidates(ui, &rows);
        } else {
            ui.label(
                RichText::new("An diesem Tag noch keine Entscheidung.")
                    .color(tokens::ON_SURFACE_VARIANT),
            );
        }
    }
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

fn draw_gantt(
    ui: &mut egui::Ui,
    plan: &[GanttBar],
    tasks: &[GanttBar],
    day: u64,
    now: SimTime,
    highlight: Option<SimTime>,
) {
    let width = ui.available_width();
    let (response, painter) =
        ui.allocate_painter(vec2(width, ROW_HEIGHT * 2.0 + 22.0), Sense::hover());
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
    for (bars, row) in [(plan, plan_row), (tasks, task_row)] {
        for bar in bars {
            let (fill, text, thin) = bar_style(bar.kind);
            let x0 = minute_x(row, bar.start_minute);
            let x1 = minute_x(row, bar.end_minute).max(x0 + 1.0);
            let inset = if thin { ROW_HEIGHT * 0.35 } else { 1.0 };
            let r = Rect::from_min_max(pos2(x0, row.top() + inset), pos2(x1, row.bottom() - inset));
            painter.rect_filled(r, CornerRadius::same(1), fill);
            if r.width() > 40.0 && !thin {
                painter.with_clip_rect(r).text(
                    r.left_center() + vec2(4.0, 0.0),
                    Align2::LEFT_CENTER,
                    &bar.label,
                    font.clone(),
                    text,
                );
            }
            if pointer.is_some_and(|p| r.expand2(vec2(0.0, inset)).contains(p)) {
                hovered = Some(bar);
            }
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
    if let Some(bar) = hovered {
        response.on_hover_text(format!(
            "{}  {:02}:{:02}–{:02}:{:02}",
            bar.label,
            bar.start_minute as u32 / 60,
            bar.start_minute as u32 % 60,
            bar.end_minute as u32 / 60,
            bar.end_minute as u32 % 60
        ));
    }
}

/// Füllung, Textfarbe und „dünn“ je Balkenart. Akzente nur mit Bedeutung:
/// Abbruch rot (mit Text „ABBR.“), laufend grün, sonst Flächentöne.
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
        BarKind::Running => (tokens::PRIMARY_CONTAINER, tokens::ON_SURFACE, false),
        BarKind::Aborted => (tokens::ERROR, tokens::SURFACE_LOWEST, false),
    }
}

/// Bedürfnisse als schmale Linien auf derselben Zeitachse wie der Gantt.
/// Abschnitte unter der kritischen Schwelle sind rot, ein kritischer
/// aktueller Wert trägt zusätzlich ein Warnzeichen.
fn draw_needs(ui: &mut egui::Ui, agent: &AgentHistory, day: u64) {
    let series = views::need_series(&agent.needs, day);
    if series.is_empty() {
        ui.label(RichText::new("noch keine Werte").color(tokens::ON_SURFACE_VARIANT));
        return;
    }
    let width = ui.available_width();
    let font = FontId::monospace(10.0);
    for (need, points) in series {
        let last = points.last().map_or(0.0, |p| p.1);
        let min = points.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
        let (response, painter) = ui.allocate_painter(vec2(width, 26.0), Sense::hover());
        let rect = response.rect;
        let y = |v: f32| rect.bottom() - rect.height() * v.clamp(0.0, 100.0) / 100.0;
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
        ui.add_space(3.0);
    }
}

fn draw_candidates(ui: &mut egui::Ui, rows: &[CandidateRow]) {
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
            .num_columns(10 + need_ids.len())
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
                    "Pflicht", "Weg", "Plan −", "Plan +", "Vorliebe", "Geld −", "Summe", "Anteil",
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
                    ui.label(RichText::new(format!("{mark}{}", row.rank)).monospace().color(color));
                    ui.label(RichText::new(&row.interaction).color(color));
                    ui.label(RichText::new(&row.object).monospace());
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
                        RichText::new(format!("−{:.1} ({} min)", row.route_cost, row.route_minutes))
                            .monospace(),
                    );
                    num(ui, -row.plan_penalty);
                    num(ui, row.plan_bonus);
                    num(ui, row.preference);
                    num(ui, -row.money_cost);
                    ui.label(
                        RichText::new(format!("{:7.1}", row.total))
                            .monospace()
                            .strong()
                            .color(color),
                    );
                    ui.label(RichText::new(format!("{:5.1} %", row.share * 100.0)).monospace());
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

fn main() -> eframe::Result {
    let mut args = std::env::args().skip(1);
    let mut scenario_path = None;
    let mut start = Start::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--scenario" => scenario_path = args.next(),
            "--at" => {
                let text = args.next().unwrap_or_default();
                start.at = Some(views::parse_clock(&text).unwrap_or_else(|| {
                    eprintln!("--at erwartet HH:MM, nicht `{text}`");
                    std::process::exit(2);
                }));
            }
            "--search" => start.search = args.next(),
            "-h" | "--help" => {
                println!("city_monitor [--scenario DATEI] [--at HH:MM] [--search NAME]");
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
