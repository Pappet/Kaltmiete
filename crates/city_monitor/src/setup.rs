//! Startzustand des Monitors: die Welt aus einem Szenario, Ansicht und Einheit
//! von der Kommandozeile.

use crate::buildings::UnitRef;
use crate::history::History;
use city_content::{Registry, ScenarioDef};
use city_run::{Nav, Plan};
use city_sim::SimWorld;
use city_sim::maintenance::UnitIndex;
use city_sim::player::run_up_line;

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
/// noch; für ihn ist [`run_up`].
///
/// # Errors
/// Unbekanntes Viertel, ein Spieler ohne Wohnung, oder Intents zusammen mit Kopien des Viertels: Die
/// Navigation gilt für genau eines.
pub fn build_world(registry: &Registry, scenario: &ScenarioDef) -> Result<SimWorld, String> {
    let mut plan = Plan::from_scenario(scenario)?;
    if !plan.intents.is_empty() {
        let districts = plan.districts.len();
        if districts != 1 {
            return Err(format!(
                "Intents im Szenario gehen nur mit einem Viertel, nicht mit {districts}"
            ));
        }
        plan.nav = Nav::Grid;
    }
    Ok(city_run::build(plan, registry)?.0)
}

/// Rechnet bis zur Startzeit des Szenarios und lässt den Spieler dort einziehen, wenn es
/// eine hat. Den Vorlauf zeichnet `history` mit auf: Das Fenster beginnt beim Einzug.
///
/// # Errors
/// Unlesbare Startzeit, oder wie der Einzug selbst.
pub fn run_up(
    sim: &mut SimWorld,
    history: &mut History,
    registry: &Registry,
    scenario: &ScenarioDef,
) -> Result<(), String> {
    let Some(arrival) = Plan::from_scenario(scenario)?.arrival() else {
        return Ok(());
    };
    arrival.run_up(sim, registry, |sim, to| {
        history.advance(sim, to);
        eprintln!("{}", run_up_line(sim.now(), arrival.at));
    })
}
