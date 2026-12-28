//! Startzustand des Monitors: die Welt aus einem Szenario, Ansicht und Einheit
//! von der Kommandozeile.

use crate::buildings::UnitRef;
use city_content::{Registry, ScenarioDef, resolve_intents};
use city_nav_grid::GridBackend;
use city_sim::SimWorld;
use city_sim::maintenance::UnitIndex;
use std::sync::Arc;

/// Ansicht im mittleren Bereich.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Agent,
    Inventory,
    Economy,
    Contracts,
    Buildings,
    Warnings,
}

impl Tab {
    /// Alle Ansichten in der Reihenfolge der Reiter, mit ihrem Namen für
    /// `--tab`.
    pub const ALL: [(Tab, &'static str); 6] = [
        (Tab::Agent, "bewohner"),
        (Tab::Inventory, "inventar"),
        (Tab::Economy, "wirtschaft"),
        (Tab::Contracts, "vertraege"),
        (Tab::Buildings, "gebaeude"),
        (Tab::Warnings, "warnungen"),
    ];
}

/// Liest den Wert von `--tab`.
///
/// # Errors
/// Unbekannter Name; die Meldung nennt alle.
pub fn parse_tab(text: &str) -> Result<Tab, String> {
    let found = Tab::ALL.iter().find(|(_, name)| *name == text);
    found.map(|&(tab, _)| tab).ok_or_else(|| {
        let names = Tab::ALL.map(|(_, name)| name).join(", ");
        format!("--tab erwartet eines von {names}, nicht `{text}`")
    })
}

/// Liest den Wert von `--unit`: `<viertel>/<einheit>`, z. B. `mini/c_flat_1`.
///
/// # Errors
/// Keine Einheit der bevölkerten Viertel.
pub fn parse_unit(sim: &SimWorld, text: &str) -> Result<UnitRef, String> {
    let keys = &sim.world().resource::<UnitIndex>().keys;
    let found = keys.iter().find(|key| key.0 == text);
    found.cloned().map(UnitRef::Unit).ok_or_else(|| {
        let example = keys.first().map_or("mini/a_flat_1", |key| key.0.as_str());
        format!("--unit: Einheit `{text}` gibt es nicht (erwartet z. B. `{example}`)")
    })
}

/// Ansicht beim Start: `--tab`, sonst mit `--unit` die Gebäude.
pub fn start_tab(tab: Option<Tab>, unit: Option<&UnitRef>) -> Tab {
    tab.unwrap_or(match unit {
        Some(_) => Tab::Buildings,
        None => Tab::default(),
    })
}

/// Baut die Welt zu `scenario`, das auf `registry` schon angewendet ist.
///
/// Hat das Szenario Intents, reiht sie der Monitor ein und setzt die
/// Raster-Navigation: Dann gehen die Bewohner nahe einem Fokus in LOD 0 (Issue
/// #120), und solange das so ist, rechnet die Simulation jeden Tick. Ohne
/// Intents bleibt alles in LOD 2. Zieht der Spieler erst später ein (`start`), fehlt er
/// noch; für ihn ist [`move_in`].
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
    if scenario.start.is_none() {
        move_in(&mut sim, registry, scenario)?;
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

/// Lässt den Spieler des Szenarios einziehen, falls es einen hat. Der Monitor ruft das
/// zur Startzeit auf, nachdem er den Vorlauf aufgezeichnet hat.
///
/// # Errors
/// Ein Spieler ohne Wohnung oder mit Startwerten, die jetzt nicht möglich sind.
pub fn move_in(
    sim: &mut SimWorld,
    registry: &Registry,
    scenario: &ScenarioDef,
) -> Result<(), String> {
    let Some(player) = &scenario.player else {
        return Ok(());
    };
    sim.spawn_player(registry, &scenario.district, player)
        .map(|_| ())
        .map_err(|e| format!("Spieler: {e}"))
}
