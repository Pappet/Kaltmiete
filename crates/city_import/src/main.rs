//! Import-Schritt (Gerüst für den Spike „Blender-Import“).
//!
//! Listet alle Knoten einer glTF/GLB-Datei mit ihren Custom Properties
//! (`extras`) auf. Knoten-Präfixe nach den Blender-Konventionen:
//! `UNIT_`, `ROOM_`, `PORTAL_`, Bauelemente, Smart Objects und Slots.
//!
//! ```text
//! cargo run -p city_import -- assets/spikes/testwohnung.glb
//! ```

use std::process::ExitCode;

const KNOWN_PREFIXES: &[&str] = &["UNIT_", "ROOM_", "PORTAL_", "ELEM_", "OBJ_", "SLOT_"];

fn main() -> ExitCode {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("Aufruf: city_import <datei.glb>");
        return ExitCode::from(2);
    };
    let document = match gltf::Gltf::open(&path) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("{path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    for node in document.nodes() {
        let name = node.name().unwrap_or("<unbenannt>");
        let kind = KNOWN_PREFIXES
            .iter()
            .find(|p| name.starts_with(**p))
            .copied()
            .unwrap_or("-");
        let extras = node
            .extras()
            .as_ref()
            .map(|raw| raw.get().to_owned())
            .unwrap_or_default();
        println!("{kind:8} {name:40} {extras}");
    }
    ExitCode::SUCCESS
}
