//! Der Weltaufbau für alle Programme, die die Simulation starten (Notiz 0088).
//!
//! [`build`] stellt die Welt bei Tick 0 her, [`Arrival`] rechnet bis zum Einzug des
//! Spielers vor. Die Reihenfolge steht nur hier: Ein Protokoll aus der Ansicht rechnet der
//! Runner nach, und beide müssen dafür dieselbe Welt bauen. Worin sich die Programme
//! unterscheiden, steht in [`Plan`].
//!
//! Das Laden eines Spielstands geht über `SimWorld::restore` und braucht hiervon nur
//! [`grid_nav`].

use city_content::{PlayerStartDef, Registry, ScenarioDef, ScenarioIntent, resolve_intents};
use city_core::{AgentId, SimTime};
use city_nav::NavBackend;
use city_nav::geometry::NavGeometry;
use city_nav_grid::GridBackend;
use city_sim::SimWorld;
use std::sync::Arc;

/// Lokale Navigation für Körper in LOD 0 (Issue #119). Ohne Agenten in LOD 0 ändert sie
/// weder Verlauf noch Hash.
#[derive(Debug, Default)]
pub enum Nav {
    #[default]
    Off,
    /// Raster aus dem Content, nur für ein einzelnes Viertel.
    Grid,
    /// Raster über eine fertige Geometrie des ersten Viertels; Kopien bleiben ohne.
    Geometry(NavGeometry),
}

/// Welche Welt gebaut wird. Das Szenario muss auf die Registry schon angewendet sein.
#[derive(Debug)]
pub struct Plan<'a> {
    pub seed: u64,
    /// Viertel in Bevölkerungsreihenfolge, das Original zuerst. Spieler und Eingaben
    /// gehören dorthin.
    pub districts: Vec<String>,
    pub player: Option<&'a PlayerStartDef>,
    /// Wann er einzieht; `None`: mit den Bewohnern bei Tick 0 (Notiz 0060).
    pub start: Option<SimTime>,
    /// Zusätzliche anonyme Last-Agenten ohne Ort.
    pub load_agents: u32,
    pub nav: Nav,
    /// Eingaben zu festen Zeiten (Issue #120).
    pub intents: &'a [ScenarioIntent],
}

impl<'a> Plan<'a> {
    /// Alles, was das Szenario nennt, ohne Last-Agenten und ohne Navigation.
    ///
    /// # Errors
    /// Unlesbare Startzeit.
    pub fn from_scenario(scenario: &'a ScenarioDef) -> Result<Self, String> {
        Ok(Self {
            seed: scenario.seed,
            districts: scenario.districts(),
            player: scenario.player.as_ref(),
            start: scenario.start_time().map_err(|e| e.to_string())?,
            load_agents: 0,
            nav: Nav::Off,
            intents: &scenario.intents,
        })
    }

    /// Der Spieler, den [`build`] noch nicht einziehen lässt.
    pub fn arrival(&self) -> Option<Arrival<'a>> {
        Some(Arrival {
            district: self.districts.first()?.clone(),
            player: self.player?,
            at: self.start?,
        })
    }
}

/// Baut die Welt bei Tick 0 und liefert sie mit der Zahl der Bewohner. Ein Spieler mit
/// Startzeit fehlt noch, siehe [`Plan::arrival`]. Eingaben nach dem Ende eines Laufs bleiben
/// ungenutzt.
///
/// # Errors
/// Unbekanntes Viertel, ein Spieler ohne Wohnung, [`Nav::Grid`] mit Kopien des Viertels oder
/// eine Eingabe, die nicht zum Content passt.
pub fn build(plan: Plan<'_>, registry: &Registry) -> Result<(SimWorld, usize), String> {
    let mut sim = SimWorld::new(plan.seed, registry);
    let mut residents = 0;
    for district in &plan.districts {
        residents += sim
            .populate_district(registry, district)
            .map_err(|e| format!("Viertel `{district}`: {e}"))?
            .residents;
    }
    let first = plan.districts.first();
    if let (Some(player), Some(district), None) = (plan.player, first, plan.start) {
        move_in(&mut sim, registry, district, player)?;
    }
    // Kleine IDs kollidieren nie mit generierten.
    for i in 0..plan.load_agents {
        sim.spawn_agent(AgentId(i));
    }
    let nav = match plan.nav {
        Nav::Off => None,
        Nav::Grid => Some(grid_nav(registry, &plan.districts)?),
        Nav::Geometry(geometry) => Some((Arc::new(GridBackend) as _, geometry)),
    };
    if let Some((backend, geometry)) = nav {
        sim.set_nav(backend, geometry)
            .map_err(|e| format!("Raster-Navigation: {e}"))?;
    }
    if let Some(district) = first {
        let intents =
            resolve_intents(registry, district, plan.intents).map_err(|e| e.to_string())?;
        for (tick, intent) in intents {
            sim.push_intent(tick, intent)
                .map_err(|e| format!("Intent für {tick}: {e}"))?;
        }
    }
    Ok((sim, residents))
}

/// Raster-Navigation des einzigen Viertels. Eine Geometrie gilt für genau eines.
///
/// # Errors
/// Mehrere Viertel oder ein unbekanntes.
pub fn grid_nav(
    registry: &Registry,
    districts: &[String],
) -> Result<(Arc<dyn NavBackend>, NavGeometry), String> {
    let [district] = districts else {
        return Err(format!(
            "Raster-Navigation: nur ein Viertel, nicht {}",
            districts.len()
        ));
    };
    let geometry = city_graybox::registry_nav_geometry(registry, district)
        .ok_or_else(|| format!("Raster-Navigation: Viertel `{district}` fehlt"))?;
    Ok((Arc::new(GridBackend), geometry))
}

/// Ein Spieler, der erst im Lauf einzieht (Notiz 0060).
#[derive(Clone, Debug)]
pub struct Arrival<'a> {
    district: String,
    player: &'a PlayerStartDef,
    /// Wann.
    pub at: SimTime,
}

impl Arrival<'_> {
    /// Rechnet ohne Spieler bis [`at`](Self::at) und lässt ihn dort einziehen. `advance`
    /// bringt die Welt je Aufruf bis zur genannten Zeit, das Ende eines Spieltags oder der
    /// Einzug; so kann es den Verlauf aufzeichnen oder den Stand melden.
    ///
    /// # Errors
    /// Wie [`Self::move_in`], oder die Zeit ist schon vorbei.
    pub fn run_up(
        &self,
        sim: &mut SimWorld,
        registry: &Registry,
        advance: impl FnMut(&mut SimWorld, SimTime),
    ) -> Result<(), String> {
        sim.run_to_entry_with(registry, &self.district, self.player, self.at, advance)
            .map(|_| ())
            .map_err(|e| format!("Spieler: {e}"))
    }

    /// Lässt ihn jetzt einziehen, für Programme, die selbst bis dahin rechnen.
    ///
    /// # Errors
    /// Ein Spieler ohne Wohnung oder mit unmöglichen Startwerten.
    pub fn move_in(&self, sim: &mut SimWorld, registry: &Registry) -> Result<(), String> {
        move_in(sim, registry, &self.district, self.player)
    }
}

fn move_in(
    sim: &mut SimWorld,
    registry: &Registry,
    district: &str,
    player: &PlayerStartDef,
) -> Result<(), String> {
    sim.spawn_player(registry, district, player)
        .map(|_| ())
        .map_err(|e| format!("Spieler: {e}"))
}

#[cfg(test)]
mod tests;
