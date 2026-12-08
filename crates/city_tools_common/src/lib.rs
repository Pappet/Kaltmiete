//! SPECTRUM-Look für die eframe/egui-Tools: Farbtokens, Theme und Studio-Header.
//!
//! Regeln (Auszug): Tiefe über Flächentöne statt Linien, Akzentfarben nur mit
//! Bedeutung, scharfe Ecken für Struktur, Pillen für Zustand, kein Kursiv.
//! Space Grotesk und Manrope werden eingebunden, sobald die Schriftdateien im
//! Repository liegen; bis dahin nutzt egui seine Standardschriften.

use egui::{Color32, CornerRadius, RichText, Stroke};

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
    egui::Frame::new()
        .fill(tokens::SURFACE_HIGH)
        .corner_radius(CornerRadius::same(255))
        .inner_margin(egui::Margin::symmetric(10, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(format!("● {}", label.to_uppercase()))
                    .color(color)
                    .size(11.0),
            );
        });
}
