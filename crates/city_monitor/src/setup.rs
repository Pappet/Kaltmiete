//! Welt des Monitors aus einem Szenario.

use city_content::{Registry, ScenarioDef, resolve_intents};
use city_nav_grid::GridBackend;
use city_sim::SimWorld;
use std::sync::Arc;

/// Baut die Welt zu `scenario`, das auf `registry` schon angewendet ist.
///
/// Hat das Szenario Intents, reiht sie der Monitor ein und setzt die
/// Raster-Navigation: Dann gehen die Bewohner nahe einem Fokus in LOD 0 (Issue
/// #120), und solange das so ist, rechnet die Simulation jeden Tick. Ohne
/// Intents bleibt alles in LOD 2.
///
/// # Errors
/// Unbekanntes Viertel, ein Spieler ohne Wohnung, oder Intents zusammen mit Kopien des Viertels: Die
/// Navigation gilt für genau eines.
pub fn build_world(registry: &Registry, scenario: &ScenarioDef) -> Result<SimWorld, String> {
    let mut sim = SimWorld::new(scenario.seed, registry);
    let districts = scenario.districts();
    for district in &districts {
        sim.populate_district(registry, district)
            .map_err(|e| format!("Viertel `{district}`: {e}"))?;
    }
    if let Some(player) = &scenario.player {
        sim.spawn_player(registry, &scenario.district, player)
            .map_err(|e| format!("Spieler: {e}"))?;
    }
    if scenario.intents.is_empty() {
        return Ok(sim);
    }
    let [district] = districts.as_slice() else {
        return Err(format!(
            "Intents im Szenario gehen nur mit einem Viertel, nicht mit {}",
            districts.len()
        ));
    };
    let geometry = city_graybox::registry_nav_geometry(registry, district)
        .ok_or_else(|| format!("Raster-Navigation: Viertel `{district}` fehlt"))?;
    sim.set_nav(Arc::new(GridBackend), geometry)
        .map_err(|e| format!("Raster-Navigation: {e}"))?;
    let intents =
        resolve_intents(registry, district, &scenario.intents).map_err(|e| e.to_string())?;
    for (tick, intent) in intents {
        sim.push_intent(tick, intent)
            .map_err(|e| format!("Intent für {tick}: {e}"))?;
    }
    Ok(sim)
}
