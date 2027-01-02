//! Wie die Bilder wirklich ins Fenster kommen (Issue #369).
//!
//! Die Messung verlangt „ohne VSync“. Was daraus wird, sagt Bevy nicht: Es nimmt die erste Art,
//! die Treiber und Fenstersystem anbieten ([`ORDER`]), und meldet das auch im Log nicht. Hier
//! wird dieselbe Liste noch einmal gefragt.

use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::renderer::{RenderAdapter, RenderInstance};
use bevy::winit::WINIT_WINDOWS;

/// Reihenfolge, in der Bevy bei `PresentMode::AutoNoVsync` sucht (`present_mode` in
/// `bevy_render::view::window`).
const ORDER: [&str; 3] = ["Immediate", "Mailbox", "Fifo"];

/// Zugang zu den Treibern, den nur das Zeichnen hat.
#[derive(Resource, Clone)]
pub struct Drivers(RenderInstance);

/// Gehört in `Plugin::finish`: Vorher gibt es den Zugang nicht, danach läuft das Zeichnen
/// nebenher.
pub fn finish(app: &mut App) {
    let render = app.get_sub_app(RenderApp);
    let drivers = render.and_then(|r| r.world().get_resource::<RenderInstance>());
    if let Some(drivers) = drivers.cloned() {
        app.insert_resource(Drivers(drivers));
    }
}

/// Die Art, die Bevy für dieses Fenster nimmt. `None`, wenn es sich nicht sagen lässt. Nur im
/// Hauptthread.
pub fn mode(window: Entity, drivers: &Drivers, adapter: &RenderAdapter) -> Option<String> {
    WINIT_WINDOWS.with_borrow(|windows| {
        let window = windows.get_window(window)?;
        // Nur zum Fragen. Gezeichnet wird weiter über Bevys eigene Fläche.
        let surface = drivers.0.create_surface(&**window).ok()?;
        let offered = surface.get_capabilities(adapter).present_modes;
        let offered: Vec<String> = offered.iter().map(|m| format!("{m:?}")).collect();
        first(&offered)
    })
}

fn first(offered: &[String]) -> Option<String> {
    let found = ORDER.into_iter().find(|&m| offered.iter().any(|o| o == m));
    found.map(str::to_owned)
}

/// Was die Art bedeutet.
pub fn text(mode: Option<&str>) -> String {
    match mode {
        Some("Immediate") => "sofort (Immediate), VSync ist aus".into(),
        Some("Mailbox") => "ohne Warten, das neueste Bild je Bildtakt (Mailbox)".into(),
        Some("Fifo") => "VSync an, der Treiber lässt es nicht abschalten (Fifo)".into(),
        Some(other) => other.into(),
        None => "unbekannt".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wie_bevy_waehlt() {
        let of = |modes: &[&str]| {
            let modes: Vec<String> = modes.iter().map(|m| (*m).to_owned()).collect();
            first(&modes)
        };
        assert_eq!(of(&["Fifo", "Mailbox"]).as_deref(), Some("Mailbox"));
        let all = ["Fifo", "FifoRelaxed", "Mailbox", "Immediate"];
        assert_eq!(of(&all).as_deref(), Some("Immediate"));
        assert_eq!(of(&["Fifo"]).as_deref(), Some("Fifo"));
        assert_eq!(of(&[]), None);
        assert!(text(Some("Fifo")).contains("VSync an"));
    }
}
