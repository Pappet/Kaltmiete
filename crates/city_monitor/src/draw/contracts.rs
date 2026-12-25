//! Ansicht VERTRÄGE.

use super::{empty, heading, stat};
use city_core::{AgentId, Money};
use city_monitor::contracts::{
    ContractRow, ContractsView, dunning_label, end_label, moves_out_text, notice_text,
    satisfaction_text,
};
use city_monitor::views::day_clock;
use city_sim::DunningStage;
use city_sim::maintenance::UnitKey;
use city_tools_common::{Column, Table, TableRow, card, tokens};
use eframe::egui::{self, Color32, CursorIcon, RichText, Sense};

/// Klick in einer Vertragszeile.
pub enum Click {
    Unit(UnitKey),
    Agent(AgentId),
}

fn dunning_color(stage: DunningStage) -> Color32 {
    match stage {
        DunningStage::None => tokens::ON_SURFACE_VARIANT,
        DunningStage::Reminder | DunningStage::SecondReminder => tokens::TERTIARY,
        DunningStage::Terminated => tokens::ERROR,
    }
}

pub fn show(ui: &mut egui::Ui, view: &ContractsView) -> Option<Click> {
    let mut clicked = None;
    summary(ui, view);
    ui.add_space(8.0);
    card(ui, |ui| active(ui, &view.active, &mut clicked));
    ui.add_space(8.0);
    card(ui, |ui| ended(ui, &view.ended, &mut clicked));
    clicked
}

fn summary(ui: &mut egui::Ui, view: &ContractsView) {
    let sums = &view.summary;
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            for (label, value) in [
                ("Laufend", sums.active.to_string()),
                ("Davon gekündigt", sums.noticed.to_string()),
                ("Mit Rückstand", sums.in_arrears.to_string()),
                ("Rückstände", sums.arrears.to_string()),
                ("Beendet", sums.ended.to_string()),
            ] {
                stat(ui, label, &value, "");
                ui.add_space(16.0);
            }
        });
    });
}

fn active(ui: &mut egui::Ui, rows: &[ContractRow], clicked: &mut Option<Click>) {
    const COLUMNS: [Column; 11] = [
        Column::text("Wohnung", 92.0),
        Column::text("Mieter", 0.0),
        Column::text("Vermieter", 104.0),
        Column::number("Kaltmiete", 66.0),
        Column::number("Nebenk.", 58.0),
        Column::number("Minderung", 66.0),
        Column::text("Rückstand (seit)", 166.0),
        Column::text("Mahnstufe", 74.0),
        Column::number("Zufr.", 38.0),
        Column::text("Kündigung", 134.0),
        Column::text("Auszug", 126.0),
    ];
    heading(
        ui,
        &format!(
            "Laufende Verträge · {} · Beträge je Woche · Minderung der letzten Fälligkeit · jetzt",
            rows.len()
        ),
    );
    if rows.is_empty() {
        empty(ui, "Keine laufenden Verträge");
        return;
    }
    let mut table = Table::new(ui, &COLUMNS);
    for contract in rows {
        table.row(ui, |row| {
            unit(row, contract, clicked);
            tenants(row, contract, clicked);
            row.mono(&contract.landlord, tokens::ON_SURFACE);
            row.mono(contract.cold.to_string(), tokens::ON_SURFACE);
            row.mono(contract.utilities.to_string(), tokens::ON_SURFACE);
            let reduction = contract.last_charge.map_or(Money::ZERO, |c| c.reduction);
            if reduction.is_positive() {
                row.mono(format!("-{reduction}"), tokens::TERTIARY);
            } else {
                row.muted("–");
            }
            match contract.overdue_since {
                Some(since) if contract.arrears.is_positive() => row.mono(
                    format!("⚠ {} ({})", contract.arrears, day_clock(since)),
                    tokens::TERTIARY,
                ),
                _ => row.muted("–"),
            }
            dunning(row, contract.dunning);
            match contract.satisfaction_milli {
                Some(milli) => row.mono(satisfaction_text(milli), tokens::ON_SURFACE),
                None => row.muted("–"),
            }
            match &contract.notice {
                Some(notice) => {
                    row.colored(RichText::new(notice_text(notice)).size(11.0), tokens::ERROR);
                    row.colored(
                        RichText::new(moves_out_text(notice)).size(11.0),
                        tokens::ERROR,
                    );
                }
                None => {
                    row.muted("–");
                    row.muted("–");
                }
            }
        });
    }
}

fn ended(ui: &mut egui::Ui, rows: &[ContractRow], clicked: &mut Option<Click>) {
    const COLUMNS: [Column; 10] = [
        Column::text("Wohnung", 92.0),
        Column::text("Mieter", 0.0),
        Column::text("Vermieter", 104.0),
        Column::text("Grund", 80.0),
        Column::text("Ende", 96.0),
        Column::text("Kündigung", 150.0),
        Column::text("Mahnstufe", 74.0),
        Column::number("Rückstand", 80.0),
        Column::number("Aus Kaution", 80.0),
        Column::number("Abgeschr.", 80.0),
    ];
    heading(ui, &format!("Beendete Verträge · {}", rows.len()));
    if rows.is_empty() {
        empty(ui, "Bisher kein Vertrag beendet");
        return;
    }
    let mut table = Table::new(ui, &COLUMNS);
    for contract in rows {
        // Nur beendete Verträge stehen hier.
        let Some(end) = &contract.end else {
            continue;
        };
        table.row(ui, |row| {
            unit(row, contract, clicked);
            tenants(row, contract, clicked);
            row.mono(&contract.landlord, tokens::ON_SURFACE);
            row.text(end_label(end.cause));
            row.mono(day_clock(end.at), tokens::ON_SURFACE);
            match &contract.notice {
                Some(notice) => row.text(notice_text(notice)),
                None => row.muted("–"),
            }
            dunning(row, contract.dunning);
            for amount in [contract.arrears, end.from_deposit, end.written_off] {
                if amount.is_positive() {
                    row.mono(amount.to_string(), tokens::ON_SURFACE);
                } else {
                    row.muted("–");
                }
            }
        });
    }
}

fn unit(row: &mut TableRow, contract: &ContractRow, clicked: &mut Option<Click>) {
    let link = row.link(&contract.unit.0);
    let hint = format!("{} · zur Einheit", contract.building);
    if link.is_some_and(|l| l.on_hover_text(hint).clicked()) {
        *clicked = Some(Click::Unit(contract.unit.clone()));
    }
}

fn dunning(row: &mut TableRow, stage: DunningStage) {
    row.colored(
        RichText::new(dunning_label(stage)).size(12.0),
        dunning_color(stage),
    );
}

/// Alle Mieter in einer Zelle, jeder für sich anklickbar.
fn tenants(row: &mut TableRow, contract: &ContractRow, clicked: &mut Option<Click>) {
    row.cell(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for (id, name, lives_here) in &contract.tenants {
            let color = if *lives_here {
                tokens::SECONDARY
            } else {
                tokens::ON_SURFACE_VARIANT
            };
            let label = egui::Label::new(RichText::new(name).size(12.0).color(color))
                .truncate()
                .selectable(false)
                .sense(Sense::click());
            let hint = if *lives_here {
                "Zum Bewohner"
            } else {
                "weggezogen"
            };
            let link = ui.add(label).on_hover_cursor(CursorIcon::PointingHand);
            if link.on_hover_text(hint).clicked() {
                *clicked = Some(Click::Agent(*id));
            }
        }
    });
}
