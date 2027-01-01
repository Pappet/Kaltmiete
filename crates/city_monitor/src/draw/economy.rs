//! Ansicht WIRTSCHAFT.

use super::{empty, heading, stat, toggle_right};
use city_core::Money;
use city_monitor::economy::{
    AccountRow, BusinessRow, Direction, EconomyView, HouseholdRow, OwnerRow, PlayerHouseRow,
    RejectedRow, ShopDay, signed,
};
use city_monitor::views::day_clock;
use city_tools_common::{Column, Table, TableRow, card, status_pill, tokens};
use eframe::egui::{self, CornerRadius, Rect, RichText, Sense, vec2};

/// Zeichnet die Ansicht. `day` ist der gewählte Spieltag (0-basiert), `total`
/// der Umschalter TAG / GESAMT.
pub fn show(ui: &mut egui::Ui, view: &EconomyView, day: u64, total: &mut bool) {
    summary(ui, view, day, total);
    ui.add_space(8.0);
    flows(ui, view);
    ui.add_space(8.0);
    card(ui, |ui| businesses(ui, &view.businesses));
    ui.add_space(8.0);
    card(ui, |ui| owners(ui, &view.owners));
    if let Some(house) = &view.player_house {
        ui.add_space(8.0);
        card(ui, |ui| player_house(ui, house));
    }
    ui.add_space(8.0);
    ui.columns(2, |cols| {
        card(&mut cols[0], |ui| households(ui, &view.households));
        if !view.other_accounts.is_empty() {
            card(&mut cols[1], |ui| other_accounts(ui, &view.other_accounts));
        }
    });
    if !view.rejected.is_empty() {
        ui.add_space(8.0);
        card(ui, |ui| rejected(ui, &view.rejected));
    }
}

fn summary(ui: &mut egui::Ui, view: &EconomyView, day: u64, total: &mut bool) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            let color = if view.conservation.ok() {
                tokens::PRIMARY
            } else {
                tokens::ERROR
            };
            status_pill(ui, &view.conservation.text(), color);
            ui.add_space(16.0);
            stat(
                ui,
                "Geldmenge",
                &view.total.to_string(),
                &signed(view.total_change),
            );
            toggle_right(ui, total, [&format!("TAG {}", day + 1), "GESAMT"]);
        });
        ui.horizontal_wrapped(|ui| {
            for group in view.groups() {
                stat(
                    ui,
                    &format!("{} ({})", group.name, group.accounts),
                    &group.balance.to_string(),
                    &signed(group.change),
                );
                ui.add_space(16.0);
            }
        });
    });
}

fn flows(ui: &mut egui::Ui, view: &EconomyView) {
    ui.columns(Direction::ALL.len(), |cols| {
        for (ui, (direction, title)) in cols.iter_mut().zip(Direction::ALL) {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    heading(ui, title);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(view.flow_total(direction).to_string())
                                .monospace()
                                .size(14.0),
                        );
                    });
                });
                if direction == Direction::Internal && view.lost_bookings > 0 {
                    status_pill(
                        ui,
                        &format!("unvollständig: {} Buchungen fehlen", view.lost_bookings),
                        tokens::TERTIARY,
                    );
                }
                let mut none = true;
                for row in view.flows.iter().filter(|r| r.direction == direction) {
                    none = false;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&row.category).size(12.0));
                        ui.label(
                            RichText::new(format!("{}×", row.count))
                                .monospace()
                                .size(10.0)
                                .color(tokens::ON_SURFACE_VARIANT),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(row.amount.to_string()).monospace().size(11.0));
                        });
                    });
                    bar(ui, view.flow_share(row));
                }
                if none {
                    empty(ui, "keine Buchungen");
                }
            });
        }
    });
}

/// Waagrechter Balken; alle Spalten teilen eine Skala.
fn bar(ui: &mut egui::Ui, share: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::ZERO, tokens::SURFACE_HIGH);
    let filled = vec2((rect.width() * share).max(1.0), rect.height());
    painter.rect_filled(
        Rect::from_min_size(rect.min, filled),
        CornerRadius::ZERO,
        tokens::SECONDARY,
    );
    ui.add_space(2.0);
}

/// Kontostand; im Minus rot und mit Zeichen.
fn balance(row: &mut TableRow, amount: Money) {
    if amount < Money::ZERO {
        row.mono(format!("⚠ {amount}"), tokens::ERROR);
    } else {
        row.mono(amount.to_string(), tokens::ON_SURFACE);
    }
}

fn change(row: &mut TableRow, amount: Money) {
    amount_or_dash(row, amount, signed(amount));
}

/// Null gedämpft, damit die Bewegungen auffallen.
fn amount_or_dash(row: &mut TableRow, amount: Money, text: String) {
    if amount == Money::ZERO {
        row.mono("–", tokens::ON_SURFACE_VARIANT);
    } else {
        row.mono(text, tokens::ON_SURFACE);
    }
}

fn businesses(ui: &mut egui::Ui, rows: &[BusinessRow]) {
    const COLUMNS: [Column; 10] = [
        Column::text("Betrieb", 130.0),
        Column::number("Stand", 100.0),
        Column::number("Änderung", 100.0),
        Column::number("Umsatz", 100.0),
        Column::number("Laufkunden", 100.0),
        Column::number("Einkauf", 100.0),
        Column::number("Löhne", 100.0),
        Column::number("Übrige", 100.0),
        Column::number("Geöffnet", 80.0),
        Column::text("Heute", 0.0),
    ];
    const STOCK: [Column; 2] = [
        Column::text("Betrieb", 130.0),
        Column::text("Bestand jetzt · Minuten ausverkauft im Zeitraum", 0.0),
    ];
    heading(ui, &format!("Betriebe · {}", rows.len()));
    let mut table = Table::new(ui, &COLUMNS);
    for business in rows {
        table.row(ui, |row| {
            row.text(&business.name);
            balance(row, business.balance);
            change(row, business.change);
            let income = [business.sales, business.walk_in];
            for amount in income {
                amount_or_dash(row, amount, amount.to_string());
            }
            for amount in [business.purchases, business.wages] {
                amount_or_dash(row, amount, format!("-{amount}"));
            }
            change(row, business.other);
            if business.today.is_some() {
                row.mono(format!("{} min", business.open_minutes), tokens::ON_SURFACE);
            } else {
                row.mono("–", tokens::ON_SURFACE_VARIANT);
            }
            match business.today {
                Some(ShopDay::RestDay) => row.muted(ShopDay::RestDay.label()),
                Some(day) => row.text(day.label()),
                None => row.muted("–"),
            }
        });
    }
    ui.add_space(4.0);
    let mut table = Table::new(ui, &STOCK);
    for business in rows.iter().filter(|b| !b.stock.is_empty()) {
        table.row(ui, |row| {
            row.text(&business.name);
            stock(row, business);
        });
    }
}

fn stock(row: &mut TableRow, business: &BusinessRow) {
    let cells: Vec<String> = business
        .stock
        .iter()
        .map(|cell| {
            let sold_out = match cell.sold_out_minutes {
                0 => String::new(),
                minutes => format!(" ({minutes} min aus)"),
            };
            format!("{} {}{sold_out}", cell.qty, cell.name)
        })
        .collect();
    row.colored(
        RichText::new(cells.join(" · ")).size(11.0),
        tokens::ON_SURFACE,
    );
}

fn player_house(ui: &mut egui::Ui, house: &PlayerHouseRow) {
    let since = day_clock(house.since);
    heading(
        ui,
        &format!("{} gehört dem Spieler seit {since}", house.name),
    );
    ui.horizontal_wrapped(|ui| {
        for (label, amount, note) in [
            ("Restschuld", house.owed, String::new()),
            ("Überfällig", house.open, String::new()),
            (
                "Mieten je Woche",
                house.weekly_rent,
                format!("{} Mieter", house.tenants),
            ),
            ("Mietrückstand", house.rent_arrears, String::new()),
        ] {
            stat(ui, label, &amount.to_string(), &note);
            ui.add_space(16.0);
        }
    });
}

fn owners(ui: &mut egui::Ui, rows: &[OwnerRow]) {
    // Buchungen ohne eigenen Posten gibt es bisher keine.
    let with_other = rows.iter().any(|r| r.other != Money::ZERO);
    let mut columns = vec![
        Column::text("Eigentümer", 130.0),
        Column::text("Gebäude", 0.0),
        Column::number("Stand", 100.0),
        Column::number("Änderung", 100.0),
        Column::number("Mieten", 100.0),
        Column::number("Kaution", 100.0),
        Column::number("Nebenkosten", 100.0),
        Column::number("Reparaturen", 100.0),
    ];
    if with_other {
        columns.push(Column::number("Übrige", 100.0));
    }
    columns.extend([
        Column::number("Reserviert", 80.0),
        Column::number("Mängel", 50.0),
    ]);
    heading(
        ui,
        &format!("Eigentümer · {} · Reserviert und Mängel: jetzt", rows.len()),
    );
    let mut table = Table::new(ui, &columns);
    for owner in rows {
        table.row(ui, |row| {
            row.mono(&owner.key, tokens::ON_SURFACE);
            row.muted(owner.buildings.join(", "));
            balance(row, owner.balance);
            change(row, owner.change);
            for amount in [owner.rent, owner.deposits_kept] {
                amount_or_dash(row, amount, amount.to_string());
            }
            for amount in [owner.utilities, owner.repairs] {
                amount_or_dash(row, amount, format!("-{amount}"));
            }
            if with_other {
                change(row, owner.other);
            }
            amount_or_dash(row, owner.committed, owner.committed.to_string());
            match owner.open_defects {
                0 => row.mono("–", tokens::ON_SURFACE_VARIANT),
                open => row.mono(format!("⚠ {open}"), tokens::TERTIARY),
            }
        });
    }
}

fn households(ui: &mut egui::Ui, rows: &[HouseholdRow]) {
    const COLUMNS: [Column; 4] = [
        Column::text("Wohnung", 0.0),
        Column::number("Pers.", 34.0),
        Column::number("Stand", 84.0),
        Column::number("Änderung", 80.0),
    ];
    heading(
        ui,
        &format!("Haushaltskassen · {} · Personen: jetzt", rows.len()),
    );
    ui.columns(2, |cols| {
        for (ui, half) in cols
            .iter_mut()
            .zip(rows.chunks(rows.len().div_ceil(2).max(1)))
        {
            let mut table = Table::new(ui, &COLUMNS);
            for household in half {
                table.row(ui, |row| {
                    row.mono(&household.home, tokens::ON_SURFACE);
                    match household.members {
                        0 => row.muted("weg"),
                        members => row.mono(members.to_string(), tokens::ON_SURFACE),
                    }
                    balance(row, household.balance);
                    change(row, household.change);
                });
            }
        }
    });
}

fn other_accounts(ui: &mut egui::Ui, rows: &[AccountRow]) {
    const COLUMNS: [Column; 3] = [
        Column::text("Konto", 0.0),
        Column::number("Stand", 90.0),
        Column::number("Änderung", 90.0),
    ];
    heading(ui, &format!("Übrige Konten · {}", rows.len()));
    let mut table = Table::new(ui, &COLUMNS);
    for account in rows {
        table.row(ui, |row| {
            row.mono(&account.name, tokens::ON_SURFACE);
            balance(row, account.balance);
            change(row, account.change);
        });
    }
}

fn rejected(ui: &mut egui::Ui, rows: &[RejectedRow]) {
    const COLUMNS: [Column; 6] = [
        Column::text("Zeit", 100.0),
        Column::text("Art", 130.0),
        Column::text("Von", 160.0),
        Column::text("An", 160.0),
        Column::number("Betrag", 90.0),
        Column::text("Grund", 0.0),
    ];
    heading(ui, &format!("Abgelehnte Buchungen · {}", rows.len()));
    let mut table = Table::new(ui, &COLUMNS);
    for booking in rows {
        table.row(ui, |row| {
            row.mono(day_clock(booking.at), tokens::ON_SURFACE);
            row.text(&booking.category);
            row.mono(&booking.from, tokens::ON_SURFACE);
            row.mono(&booking.to, tokens::ON_SURFACE);
            row.mono(booking.amount.to_string(), tokens::ON_SURFACE);
            row.colored(
                RichText::new(format!("⚠ {}", booking.reason)).size(12.0),
                tokens::TERTIARY,
            );
        });
    }
}
