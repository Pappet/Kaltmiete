//! Ansicht GEBÄUDE.

use super::{chart, empty, heading, stat, toggle_right};
use city_content::SatisfactionBalance;
use city_core::{AgentId, Money, PlaceId};
use city_monitor::buildings::{
    ChainKind, ChainRow, DefectRow, JobState, ObjectRow, TempChart, TempLevel, UnitRef, UnitRow,
    age_text, coldest_room,
};
use city_monitor::contracts::{
    ContractRow, SatisfactionState, Tenancy, dunning_label, end_label, low_days_text,
    moves_out_text, notice_text, part_rows, satisfaction_note, satisfaction_text,
};
use city_monitor::views::day_clock;
use city_tools_common::{Column, Table, card, section_label, status_pill, tokens};
use eframe::egui::{self, Color32, CornerRadius, Rect, RichText, Sense, vec2};

/// Farbe einer Temperaturstufe; das Wort dazu gibt [`level_name`].
pub fn level_color(level: TempLevel) -> Color32 {
    match level {
        TempLevel::Unheated => tokens::ON_SURFACE_VARIANT,
        TempLevel::Warm => tokens::PRIMARY,
        TempLevel::Cool => tokens::TERTIARY,
        TempLevel::Cold => tokens::ERROR,
    }
}

pub fn level_name(level: TempLevel) -> &'static str {
    match level {
        TempLevel::Unheated => "unbeheizt",
        TempLevel::Warm => "warm",
        TempLevel::Cool => "kühl",
        TempLevel::Cold => "kalt",
    }
}

fn job_color(state: JobState) -> Color32 {
    match state {
        JobState::Unreported | JobState::NoDeadline | JobState::Retry => tokens::TERTIARY,
        JobState::Reported | JobState::Queued | JobState::Assigned | JobState::Underway => {
            tokens::SECONDARY
        }
        JobState::Fixed => tokens::PRIMARY,
    }
}

/// Wort und Farbe eines Ketteneintrags.
fn chain_style(kind: ChainKind) -> (&'static str, Color32) {
    match kind {
        ChainKind::Failure => ("AUSFALL", tokens::ERROR),
        ChainKind::Report => ("MELDUNG", tokens::SECONDARY),
        ChainKind::Order => ("AUFTRAG", tokens::SECONDARY),
        ChainKind::Repair => ("REPARATUR", tokens::PRIMARY),
        ChainKind::Cooling(level) => ("KÜHLT AUS", level_color(level)),
        ChainKind::Warming(level) => ("WÄRMT AUF", level_color(level)),
        ChainKind::Rent => ("MIETE", tokens::TERTIARY),
        ChainKind::Dunning => ("MAHNUNG", tokens::TERTIARY),
        ChainKind::Notice => ("KÜNDIGUNG", tokens::ERROR),
        ChainKind::MoveOut => ("AUSZUG", tokens::ERROR),
        ChainKind::Illness => ("KRANK", tokens::ERROR),
        ChainKind::Recovery => ("GESUND", tokens::PRIMARY),
        ChainKind::Other => ("EREIGNIS", tokens::ON_SURFACE_VARIANT),
    }
}

/// Liste der Einheiten nach Gebäude. Gibt die angeklickte zurück; `reveal`
/// rollt zur gewählten.
pub fn unit_list(
    ui: &mut egui::Ui,
    units: &[UnitRow],
    selected: Option<&UnitRef>,
    reveal: bool,
    defects_only: &mut bool,
) -> Option<UnitRef> {
    ui.add_space(8.0);
    let shown: Vec<&UnitRow> = units
        .iter()
        .filter(|u| !*defects_only || u.open_defects > 0)
        .collect();
    section_label(
        ui,
        &format!("Einheiten · {} von {}", shown.len(), units.len()),
    );
    ui.checkbox(defects_only, "nur mit offenem Mangel");
    ui.add_space(4.0);
    let mut clicked = None;
    egui::ScrollArea::vertical()
        .id_salt("unit_list")
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if shown.is_empty() {
                empty(ui, "Kein offener Mangel");
            }
            let mut building = None;
            for unit in shown {
                // Auch gleichnamige Häuser verschiedener Viertel trennen.
                let group = (district(&unit.key), unit.building.as_str());
                if building != Some(group) {
                    building = Some(group);
                    ui.add_space(6.0);
                    let name = match unit.building.as_str() {
                        "" => "Straße und Außenwelt",
                        name => name,
                    };
                    section_label(ui, &format!("{name} · {}", group.0));
                }
                let is_selected = selected == Some(&unit.key);
                let entry = unit_entry(ui, unit, is_selected);
                if is_selected && reveal {
                    entry.scroll_to_me(Some(egui::Align::Center));
                }
                if entry.clicked() {
                    clicked = Some(unit.key.clone());
                }
            }
        });
    clicked
}

fn district(key: &UnitRef) -> &str {
    match key {
        UnitRef::Unit(unit) => unit.0.split('/').next().unwrap_or_default(),
        UnitRef::Outside(district) => district,
    }
}

fn unit_entry(ui: &mut egui::Ui, unit: &UnitRow, selected: bool) -> egui::Response {
    let fill = if selected {
        tokens::SURFACE_HIGHEST
    } else {
        tokens::SURFACE_LOW
    };
    let label = |ui: &mut egui::Ui, text: RichText| {
        ui.add(egui::Label::new(text).selectable(false));
    };
    egui::Frame::new()
        .fill(fill)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                label(ui, RichText::new(&unit.name).size(12.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(room) = coldest_room(unit) {
                        let text = format!("{} {:4.1} °C", level_name(room.level), room.temp);
                        label(
                            ui,
                            RichText::new(text)
                                .monospace()
                                .size(10.0)
                                .color(level_color(room.level)),
                        );
                    }
                    if unit.open_defects > 0 {
                        let word = if unit.open_defects == 1 {
                            "Mangel"
                        } else {
                            "Mängel"
                        };
                        label(
                            ui,
                            RichText::new(format!("⚠ {} {word}", unit.open_defects))
                                .size(10.0)
                                .color(tokens::TERTIARY),
                        );
                    }
                });
            });
        })
        .response
        .interact(Sense::click())
}

/// Die gewählte Einheit und ihre Daten.
pub struct Selected<'a> {
    pub unit: &'a UnitRow,
    pub tenancy: Option<Tenancy>,
    /// Grenzen und Gewichte der Zufriedenheit.
    pub rules: SatisfactionBalance,
    /// Raum der Kurve.
    pub room: Option<PlaceId>,
    pub chart: Option<TempChart>,
    pub defects: Vec<DefectRow>,
    pub chain: Vec<ChainRow>,
    /// Gewählter Spieltag (0-basiert).
    pub day: u64,
}

/// Klick in der gewählten Einheit.
pub enum Click {
    Agent(AgentId),
    Room(PlaceId),
}

/// Zeichnet die gewählte Einheit. `chain_day` schaltet die Kette auf den
/// gewählten Tag.
pub fn unit(ui: &mut egui::Ui, selected: &Selected, chain_day: &mut bool) -> Option<Click> {
    let mut clicked = unit_head(ui, selected.unit).map(Click::Agent);
    ui.add_space(8.0);
    if matches!(selected.unit.key, UnitRef::Unit(_)) {
        let former = card(ui, |ui| match &selected.tenancy {
            Some(tenancy) => show_tenancy(ui, tenancy, &selected.rules),
            None => {
                heading(ui, "Mietverhältnis");
                empty(ui, "kein Mietvertrag");
                None
            }
        });
        clicked = clicked.or(former.map(Click::Agent));
        ui.add_space(8.0);
    }
    if !selected.unit.rooms.is_empty() {
        side_by_side(ui, 290.0, |left, right| {
            if let Some(place) = card(left, |ui| rooms(ui, selected)) {
                clicked = Some(Click::Room(place));
            }
            card(right, |ui| temperature(ui, selected));
        });
        ui.add_space(8.0);
    }
    card(ui, |ui| defects(ui, &selected.defects));
    ui.add_space(8.0);
    side_by_side(ui, 440.0, |left, right| {
        card(left, |ui| objects(ui, &selected.unit.objects));
        card(right, |ui| {
            chain(ui, &selected.chain, selected.day, chain_day);
        });
    });
    clicked
}

/// Zwei Spalten, die linke mit fester Breite.
fn side_by_side(
    ui: &mut egui::Ui,
    left: f32,
    add_contents: impl FnOnce(&mut egui::Ui, &mut egui::Ui),
) {
    let area = ui.available_rect_before_wrap();
    let split = area.left() + left;
    let child = |ui: &mut egui::Ui, min: f32, max: f32| {
        let rect = Rect::from_x_y_ranges(min..=max, area.y_range());
        ui.new_child(egui::UiBuilder::new().max_rect(rect))
    };
    let mut first = child(ui, area.left(), split);
    let mut second = child(ui, split + 8.0, area.right());
    add_contents(&mut first, &mut second);
    let used = first.min_rect().union(second.min_rect());
    ui.allocate_rect(used, Sense::hover());
}

fn unit_head(ui: &mut egui::Ui, unit: &UnitRow) -> Option<AgentId> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new(&unit.name).size(20.0).strong());
        let key = match &unit.key {
            UnitRef::Unit(key) => key.0.as_str(),
            UnitRef::Outside(district) => district.as_str(),
        };
        let building = match unit.building.as_str() {
            "" => String::new(),
            building => format!("{building} · "),
        };
        ui.label(
            RichText::new(format!("{building}{key} · Eigentümer {}", unit.owner))
                .color(tokens::ON_SURFACE_VARIANT),
        );
        if unit.open_defects > 0 {
            status_pill(
                ui,
                &format!("offene Mängel: {}", unit.open_defects),
                tokens::TERTIARY,
            );
        }
        if !unit.heated && !unit.rooms.is_empty() {
            status_pill(ui, "unbeheizt", tokens::ON_SURFACE_VARIANT);
        }
    });
    ui.horizontal_wrapped(|ui| {
        section_label(ui, "Bewohner");
        if unit.residents.is_empty() {
            empty(ui, "keine");
        }
        for (id, name) in &unit.residents {
            if ui
                .small_button(name)
                .on_hover_text("Bewohner im Detail anzeigen")
                .clicked()
            {
                clicked = Some(*id);
            }
        }
    });
    clicked
}

/// Vertrag, Zufriedenheit und Teilfaktoren. Gibt einen angeklickten früheren
/// Mieter zurück; die jetzigen stehen im Kopf.
fn show_tenancy(
    ui: &mut egui::Ui,
    tenancy: &Tenancy,
    rules: &SatisfactionBalance,
) -> Option<AgentId> {
    let contract = &tenancy.contract;
    match &contract.end {
        Some(end) => heading(
            ui,
            &format!(
                "Mietverhältnis · beendet {}: {}",
                day_clock(end.at),
                end_label(end.cause)
            ),
        ),
        None => heading(ui, "Mietverhältnis · Beträge je Woche"),
    }
    ui.horizontal_wrapped(|ui| terms(ui, contract));
    ui.add_space(4.0);
    if let Some(note) = satisfaction_note(&tenancy.satisfaction) {
        empty(ui, note);
    }
    match &tenancy.satisfaction {
        SatisfactionState::Ended => return former_tenants(ui, contract),
        SatisfactionState::Pending | SatisfactionState::NotRated => {}
        SatisfactionState::Rated {
            value_milli,
            low_days,
            parts,
        } => {
            ui.horizontal_wrapped(|ui| {
                stat(ui, "Zufriedenheit", &satisfaction_text(*value_milli), "");
                let color = if *low_days > 0 {
                    tokens::ERROR
                } else {
                    tokens::ON_SURFACE_VARIANT
                };
                let low = low_days_text(*low_days, rules);
                ui.label(RichText::new(low).size(11.0).color(color));
                let Some(parts) = parts else {
                    empty(ui, "· Teilfaktoren ab der nächsten Bewertung");
                    return;
                };
                for part in part_rows(parts, rules) {
                    ui.add_space(16.0);
                    let weight = format!("Gewicht {}", part.weight);
                    stat(
                        ui,
                        part.label,
                        &satisfaction_text(part.value_milli),
                        &weight,
                    );
                }
                ui.add_space(16.0);
                stat(ui, "Ziel", &satisfaction_text(parts.target), "");
            });
            if let Some(parts) = parts {
                empty(
                    ui,
                    &format!(
                        "Bewertet {} · {} min je Kopf wach im Kühlen seit der Bewertung davor",
                        day_clock(parts.at),
                        parts.cool_minutes_per_head
                    ),
                );
            }
        }
    }
    None
}

fn terms(ui: &mut egui::Ui, contract: &ContractRow) {
    let utilities = format!("+ {} Nebenkosten", contract.utilities);
    stat(ui, "Kaltmiete", &contract.cold.to_string(), &utilities);
    ui.add_space(16.0);
    let reduction = contract.last_charge.map_or(Money::ZERO, |c| c.reduction);
    if reduction.is_positive() {
        stat(ui, "Minderung", &format!("-{reduction}"), "letzte Miete");
        ui.add_space(16.0);
    }
    stat(ui, "Rückstand", &contract.arrears.to_string(), "");
    ui.add_space(16.0);
    stat(ui, "Mahnstufe", dunning_label(contract.dunning), "");
    if let Some(notice) = &contract.notice {
        ui.add_space(16.0);
        let text = format!("⚠ gekündigt: {}", notice_text(notice));
        let text = match contract.end {
            Some(_) => text,
            None => format!("{text} · {}", moves_out_text(notice)),
        };
        ui.label(RichText::new(text).size(12.0).color(tokens::ERROR));
    }
}

fn former_tenants(ui: &mut egui::Ui, contract: &ContractRow) -> Option<AgentId> {
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        section_label(ui, "Frühere Mieter");
        for (id, name, _) in &contract.tenants {
            let button = ui.small_button(name);
            if button.on_hover_text("Aufzeichnung zeigen").clicked() {
                clicked = Some(*id);
            }
        }
    });
    clicked
}

/// Räume mit jetziger Temperatur; ein Klick wählt den Raum der Kurve.
fn rooms(ui: &mut egui::Ui, selected: &Selected) -> Option<PlaceId> {
    const COLUMNS: [Column; 3] = [
        Column::text("Raum", 0.0),
        Column::number("Jetzt", 50.0),
        Column::text("Stufe", 60.0),
    ];
    heading(ui, &format!("Räume · {}", selected.unit.rooms.len()));
    let mut clicked = None;
    let mut table = Table::new(ui, &COLUMNS);
    for room in &selected.unit.rooms {
        table.row(ui, |row| {
            let mark = if selected.room == Some(room.place) {
                "▶ "
            } else {
                ""
            };
            let link = row.link(format!("{mark}{}", room.key));
            if link.is_some_and(|l| l.on_hover_text("Verlauf zeigen").clicked()) {
                clicked = Some(room.place);
            }
            let color = level_color(room.level);
            row.mono(format!("{:.1} °C", room.temp), color);
            row.colored(RichText::new(level_name(room.level)).size(12.0), color);
        });
    }
    clicked
}

fn temperature(ui: &mut egui::Ui, selected: &Selected) {
    let rooms = &selected.unit.rooms;
    let room = rooms.iter().find(|r| selected.room == Some(r.place));
    let (Some(room), Some(chart)) = (room, &selected.chart) else {
        empty(ui, "Kein Raum gewählt");
        return;
    };
    heading(
        ui,
        &format!(
            "Temperatur · {} · Tag {} · gestrichelt: außen",
            room.key,
            selected.day + 1
        ),
    );
    chart::temperature(ui, chart, &room.key);
}

fn defects(ui: &mut egui::Ui, rows: &[DefectRow]) {
    const COLUMNS: [Column; 6] = [
        Column::text("Objekt", 220.0),
        Column::text("Ausfall", 96.0),
        Column::number("Alter", 80.0),
        Column::text("Gemeldet", 210.0),
        Column::text("Frist", 96.0),
        Column::text("Auftrag", 0.0),
    ];
    heading(ui, "Mängel · offene zuerst · behobene der letzten 14 Tage");
    if rows.is_empty() {
        empty(ui, "Keine Mängel");
        return;
    }
    let mut table = Table::new(ui, &COLUMNS);
    for defect in rows {
        table.row(ui, |row| {
            let open = defect.fixed_at.is_none();
            let urgent = if defect.urgent && open {
                " · dringend"
            } else {
                ""
            };
            let text = format!("{}{urgent}", defect.object_label);
            if open {
                row.text(text);
            } else {
                row.muted(text);
            }
            row.mono(day_clock(defect.failed_at), tokens::ON_SURFACE);
            row.mono(
                age_text(defect.age_ticks),
                if open {
                    tokens::TERTIARY
                } else {
                    tokens::ON_SURFACE_VARIANT
                },
            );
            match &defect.report {
                Some(report) => {
                    row.text(format!("{} von {}", day_clock(report.at), report.reporter));
                    match report.deadline {
                        Some(deadline) => row.mono(day_clock(deadline), tokens::ON_SURFACE),
                        None => row.muted("keine"),
                    }
                }
                None => {
                    row.muted("–");
                    row.muted("–");
                }
            }
            row.colored(
                RichText::new(format!("● {}", defect.job.text)).size(12.0),
                job_color(defect.job.state),
            );
        });
    }
}

fn objects(ui: &mut egui::Ui, rows: &[ObjectRow]) {
    const COLUMNS: [Column; 5] = [
        Column::text("Objekt", 80.0),
        Column::text("Schlüssel", 0.0),
        Column::text("Zustand", 44.0),
        Column::number("", 24.0),
        Column::text("Status", 100.0),
    ];
    heading(ui, &format!("Objekte · {} · Zustand 0 bis 100", rows.len()));
    if rows.is_empty() {
        empty(ui, "Keine Objekte");
        return;
    }
    let mut table = Table::new(ui, &COLUMNS);
    for object in rows {
        let (status, color) = match (object.broken, object.at_risk) {
            (true, _) => ("⚠ kaputt", tokens::ERROR),
            (false, true) => ("⚠ ausfallgefährdet", tokens::TERTIARY),
            (false, false) => ("● in Ordnung", tokens::PRIMARY),
        };
        table.row(ui, |row| {
            row.text(&object.type_name);
            // Das Viertel vor dem Schlüssel steht schon im Kopf der Einheit.
            let key = object.key.rsplit('/').next().unwrap_or(&object.key);
            row.colored(
                RichText::new(key).monospace().size(10.0),
                tokens::ON_SURFACE_VARIANT,
            );
            row.cell(|ui| condition_bar(ui, object.condition, color));
            row.mono(object.condition.to_string(), tokens::ON_SURFACE);
            row.colored(RichText::new(status).size(11.0), color);
        });
    }
}

fn condition_bar(ui: &mut egui::Ui, condition: u8, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::ZERO, tokens::SURFACE_HIGHEST);
    let filled = vec2(rect.width() * f32::from(condition) / 100.0, rect.height());
    painter.rect_filled(
        Rect::from_min_size(rect.min, filled),
        CornerRadius::ZERO,
        color,
    );
}

fn chain(ui: &mut egui::Ui, rows: &[ChainRow], day: u64, chain_day: &mut bool) {
    const COLUMNS: [Column; 3] = [
        Column::text("Zeit", 80.0),
        Column::text("Art", 74.0),
        Column::text("Ereignis", 0.0),
    ];
    ui.horizontal(|ui| {
        heading(ui, &format!("Ereigniskette · {}", rows.len()));
        toggle_right(ui, chain_day, ["GANZER LAUF", &format!("TAG {}", day + 1)]);
    });
    if rows.is_empty() {
        empty(ui, "Keine Ereignisse");
        return;
    }
    let mut table = Table::new(ui, &COLUMNS);
    for event in rows {
        let (word, color) = chain_style(event.kind);
        table.row(ui, |row| {
            row.mono(day_clock(event.at), tokens::ON_SURFACE);
            row.colored(RichText::new(format!("● {word}")).size(10.0), color);
            row.colored(RichText::new(&event.text).size(11.0), tokens::ON_SURFACE);
        });
    }
}
