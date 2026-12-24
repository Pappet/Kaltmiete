//! Ansicht WARNUNGEN.

use super::empty;
use city_monitor::views::day_clock;
use city_monitor::warnings::{Jump, WarningCounts, WarningKind, WarningRow};
use city_tools_common::{Column, Table, card, section_label, status_pill, tokens};
use eframe::egui::{self, Color32, RichText};

/// Rot, was nie sein darf; orange, was Aufmerksamkeit braucht.
fn kind_color(kind: WarningKind) -> Color32 {
    match kind {
        WarningKind::BusinessNegative | WarningKind::MoneyNotConserved => tokens::ERROR,
        _ => tokens::TERTIARY,
    }
}

/// Zeichnet die Liste. Jede Zeile kommt mit ihrem Sprungziel; der Klick gibt
/// es zurück.
pub fn show(
    ui: &mut egui::Ui,
    rows: &[(WarningRow, Option<Jump>)],
    counts: WarningCounts,
    filter: &mut Option<WarningKind>,
) -> Option<Jump> {
    const COLUMNS: [Column; 7] = [
        Column::text("Stand", 80.0),
        Column::text("Warnung", 190.0),
        Column::text("Betrifft", 240.0),
        Column::text("Beginn", 96.0),
        Column::text("Gewarnt", 96.0),
        Column::text("Ende", 96.0),
        Column::text("Einzelheiten", 0.0),
    ];
    ui.horizontal(|ui| {
        section_label(ui, "Art");
        egui::ComboBox::from_id_salt("warning_kind")
            .selected_text(filter.map_or("alle", WarningKind::label))
            .width(220.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(filter, None, "alle");
                for kind in WarningKind::ALL {
                    ui.selectable_value(filter, Some(kind), kind.label());
                }
            });
        ui.add_space(12.0);
        if counts.active == 0 {
            status_pill(ui, "keine aktive Warnung", tokens::PRIMARY);
        }
    });
    ui.add_space(8.0);
    let mut clicked = None;
    card(ui, |ui| {
        section_label(
            ui,
            &format!(
                "Warnungen · {} · aktive zuerst, dann vergangene",
                rows.len()
            ),
        );
        if rows.is_empty() {
            empty(
                ui,
                if counts.total == 0 {
                    "Bisher keine Warnung"
                } else {
                    "Keine Warnung dieser Art"
                },
            );
            return;
        }
        let mut table = Table::new(ui, &COLUMNS);
        for (warning, target) in rows {
            table.row(ui, |row| {
                let active = warning.ended.is_none();
                let color = if active {
                    kind_color(warning.kind)
                } else {
                    tokens::ON_SURFACE_VARIANT
                };
                let state = if active { "⚠ AKTIV" } else { "BEENDET" };
                row.colored(RichText::new(state).size(10.0), color);
                row.colored(RichText::new(warning.kind.label()).size(12.0), color);
                match target {
                    Some(target) => {
                        let link = row.link(&warning.subject_name);
                        if link.is_some_and(|l| l.on_hover_text(jump_text(target)).clicked()) {
                            clicked = Some(target.clone());
                        }
                    }
                    None => row.muted(&warning.subject_name),
                }
                row.mono(day_clock(warning.since), tokens::ON_SURFACE);
                row.mono(day_clock(warning.raised), tokens::ON_SURFACE);
                match warning.ended {
                    Some(ended) => row.mono(day_clock(ended), tokens::ON_SURFACE),
                    None => row.muted("–"),
                }
                row.text(&warning.text);
            });
        }
    });
    clicked
}

fn jump_text(target: &Jump) -> &'static str {
    match target {
        Jump::Agent(_) => "Zum Bewohner",
        Jump::Unit(_) => "Zur Einheit",
        Jump::Economy => "Zur Wirtschaft",
    }
}
