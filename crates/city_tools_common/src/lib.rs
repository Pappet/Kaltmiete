//! SPECTRUM-Look für die eframe/egui-Tools: Farbtokens, Theme, Studio-Header,
//! Karten und Tabellen.
//!
//! Regeln (Auszug): Tiefe über Flächentöne statt Linien, Akzentfarben nur mit
//! Bedeutung, scharfe Ecken für Struktur, Pillen für Zustand, kein Kursiv.
//! Space Grotesk und Manrope werden eingebunden, sobald die Schriftdateien im
//! Repository liegen; bis dahin nutzt egui seine Standardschriften.

use egui::{Color32, CornerRadius, CursorIcon, Rect, Response, RichText, Sense, Stroke};

/// Farbtokens aus SPECTRUM.
pub mod tokens {
    use egui::Color32;

    pub const SURFACE_LOWEST: Color32 = Color32::from_rgb(0x0e, 0x0e, 0x0e);
    pub const SURFACE: Color32 = Color32::from_rgb(0x13, 0x13, 0x13);
    pub const SURFACE_LOW: Color32 = Color32::from_rgb(0x1a, 0x1a, 0x1a);
    pub const SURFACE_CONTAINER: Color32 = Color32::from_rgb(0x21, 0x21, 0x21);
    pub const SURFACE_HIGH: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x2a);
    pub const SURFACE_HIGHEST: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);

    /// Aktiv, Erfolg, „gute“ Daten.
    pub const PRIMARY: Color32 = Color32::from_rgb(0xA6, 0xFF, 0x00);
    pub const PRIMARY_CONTAINER: Color32 = Color32::from_rgb(0x46, 0x70, 0x00);
    /// Informative Daten.
    pub const SECONDARY: Color32 = Color32::from_rgb(0x00, 0xE0, 0xFF);
    /// Warnung, mittlere Werte.
    pub const TERTIARY: Color32 = Color32::from_rgb(0xFF, 0x8A, 0x00);
    /// Kritisch, Stopp.
    pub const ERROR: Color32 = Color32::from_rgb(0xFF, 0x4D, 0x4D);

    pub const ON_SURFACE: Color32 = Color32::from_rgb(0xe2, 0xe2, 0xe2);
    pub const ON_SURFACE_VARIANT: Color32 = Color32::from_rgb(0x7a, 0x7a, 0x7a);
}

/// Wendet das SPECTRUM-Theme auf einen egui-Kontext an.
pub fn apply_spectrum(ctx: &egui::Context) {
    use tokens::*;
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = SURFACE;
    visuals.window_fill = SURFACE_LOW;
    visuals.extreme_bg_color = SURFACE_LOWEST;
    visuals.faint_bg_color = SURFACE_LOW;
    visuals.override_text_color = Some(ON_SURFACE);
    visuals.hyperlink_color = SECONDARY;
    visuals.selection.bg_fill = PRIMARY_CONTAINER;
    visuals.selection.stroke = Stroke::new(1.0, PRIMARY);
    visuals.window_stroke = Stroke::NONE;
    visuals.window_corner_radius = CornerRadius::same(6);

    for (widget, fill) in [
        (&mut visuals.widgets.noninteractive, SURFACE_CONTAINER),
        (&mut visuals.widgets.inactive, SURFACE_HIGH),
        (&mut visuals.widgets.hovered, SURFACE_HIGHEST),
        (&mut visuals.widgets.active, SURFACE_HIGHEST),
        (&mut visuals.widgets.open, SURFACE_HIGH),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::NONE;
        widget.corner_radius = CornerRadius::same(2);
    }
    ctx.set_visuals(visuals);
}

/// Studio-Header: `PRODUKT  STUDIO // vX.Y`.
pub fn studio_header(ui: &mut egui::Ui, product: &str, version: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(product.to_uppercase()).strong().size(16.0));
        ui.add_space(8.0);
        ui.label(
            RichText::new(format!("STUDIO // v{version}"))
                .monospace()
                .color(tokens::ON_SURFACE_VARIANT),
        );
    });
}

/// Abschnittslabel: Großbuchstaben, gedämpft.
pub fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(text.to_uppercase())
            .size(11.0)
            .color(tokens::ON_SURFACE_VARIANT),
    );
}

/// Zustandsfarbe mit Textlabel (Farbe nie ohne zweites Signal).
pub fn status_pill(ui: &mut egui::Ui, label: &str, color: Color32) {
    pill(ui, label, color);
}

/// Wie [`status_pill`], aber anklickbar.
pub fn pill_button(ui: &mut egui::Ui, label: &str, color: Color32) -> Response {
    pill(ui, label, color)
        .interact(Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
}

fn pill(ui: &mut egui::Ui, label: &str, color: Color32) -> Response {
    egui::Frame::new()
        .fill(tokens::SURFACE_HIGH)
        .corner_radius(CornerRadius::same(255))
        .inner_margin(egui::Margin::symmetric(10, 2))
        .show(ui, |ui| {
            let text = RichText::new(format!("● {}", label.to_uppercase()))
                .color(color)
                .size(11.0);
            ui.add(egui::Label::new(text).selectable(false));
        })
        .response
}

/// Karte über die ganze Breite: Tiefe über den Flächenton, ohne Rand.
pub fn card<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(tokens::SURFACE_LOW)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui)
        })
        .inner
}

/// Spalte einer [`Table`].
#[derive(Clone, Copy, Debug)]
pub struct Column {
    title: &'static str,
    /// Breite in Punkten; 0 teilt sich den Rest mit den anderen Nullen.
    width: f32,
    right: bool,
}

impl Column {
    /// Linksbündige Spalte für Text.
    pub const fn text(title: &'static str, width: f32) -> Self {
        Self {
            title,
            width,
            right: false,
        }
    }

    /// Rechtsbündige Spalte für Zahlen.
    pub const fn number(title: &'static str, width: f32) -> Self {
        Self {
            title,
            width,
            right: true,
        }
    }
}

/// Dichte Tabelle mit festen Spalten: Zeilen wechseln den Flächenton statt
/// Trennlinien, zu langer Text wird gekürzt und steht ganz im Tooltip.
pub struct Table<'a> {
    columns: &'a [Column],
    rows: usize,
}

/// Zeilenhöhe einer [`Table`].
const TABLE_ROW: f32 = 20.0;
const TABLE_GAP: f32 = 12.0;
const TABLE_MARGIN: f32 = 4.0;

impl<'a> Table<'a> {
    /// Beginnt die Tabelle mit ihrer Kopfzeile.
    pub fn new(ui: &mut egui::Ui, columns: &'a [Column]) -> Self {
        let mut table = Self { columns, rows: 0 };
        table.line(ui, Color32::TRANSPARENT, |row| {
            for column in columns {
                row.colored(
                    RichText::new(column.title.to_uppercase()).size(10.0),
                    tokens::ON_SURFACE_VARIANT,
                );
            }
        });
        table
    }

    /// Eine Zeile; `cells` füllt die Spalten von links nach rechts.
    pub fn row(&mut self, ui: &mut egui::Ui, cells: impl FnOnce(&mut TableRow)) {
        let fill = if self.rows.is_multiple_of(2) {
            tokens::SURFACE_CONTAINER
        } else {
            Color32::TRANSPARENT
        };
        self.rows += 1;
        self.line(ui, fill, cells);
    }

    fn line(&mut self, ui: &mut egui::Ui, fill: Color32, cells: impl FnOnce(&mut TableRow)) {
        let size = egui::vec2(ui.available_width(), TABLE_ROW);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
        let fixed: f32 = self.columns.iter().map(|c| c.width).sum();
        let flexible = self.columns.iter().filter(|c| c.width == 0.0).count();
        let gaps = TABLE_GAP * self.columns.len().saturating_sub(1) as f32;
        let rest = rect.width() - 2.0 * TABLE_MARGIN - fixed - gaps;
        cells(&mut TableRow {
            left: rect.left() + TABLE_MARGIN,
            rect,
            columns: self.columns.iter(),
            flexible: (rest / flexible.max(1) as f32).max(60.0),
            ui,
        });
    }
}

/// Zellen einer Zeile, von links nach rechts gefüllt.
pub struct TableRow<'a> {
    ui: &'a mut egui::Ui,
    rect: Rect,
    left: f32,
    columns: std::slice::Iter<'a, Column>,
    flexible: f32,
}

impl TableRow<'_> {
    /// Fließtext in Textfarbe.
    pub fn text(&mut self, text: impl Into<String>) {
        self.colored(RichText::new(text).size(12.0), tokens::ON_SURFACE);
    }

    /// Nebensache in gedämpfter Schrift.
    pub fn muted(&mut self, text: impl Into<String>) {
        self.colored(RichText::new(text).size(11.0), tokens::ON_SURFACE_VARIANT);
    }

    /// Zahlen, Zeiten und Schlüssel in fester Breite.
    pub fn mono(&mut self, text: impl Into<String>, color: Color32) {
        self.colored(RichText::new(text).monospace().size(11.0), color);
    }

    /// Formatierter Text in `color`.
    pub fn colored(&mut self, text: RichText, color: Color32) {
        self.cell(|ui| ui.add(egui::Label::new(text.color(color)).truncate()));
    }

    /// Text als Knopf, der auf Klick irgendwohin führt.
    pub fn link(&mut self, text: impl Into<String>) -> Option<Response> {
        let text = RichText::new(text).size(12.0).color(tokens::SECONDARY);
        self.cell(|ui| {
            ui.add(
                egui::Label::new(text)
                    .truncate()
                    .selectable(false)
                    .sense(Sense::click()),
            )
            .on_hover_cursor(CursorIcon::PointingHand)
        })
    }

    /// Beliebiger Inhalt; `None`, wenn die Zeile schon voll ist.
    pub fn cell<R>(&mut self, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
        let column = self.columns.next()?;
        let width = if column.width == 0.0 {
            self.flexible
        } else {
            column.width
        };
        let rect = Rect::from_min_size(
            egui::pos2(self.left, self.rect.top()),
            egui::vec2(width, self.rect.height()),
        );
        self.left += width + TABLE_GAP;
        let layout = if column.right {
            egui::Layout::right_to_left(egui::Align::Center)
        } else {
            egui::Layout::left_to_right(egui::Align::Center)
        };
        let mut ui = self
            .ui
            .new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
        Some(add_contents(&mut ui))
    }
}
