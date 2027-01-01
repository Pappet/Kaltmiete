//! Einzug des Spielers mitten im Lauf und seine Startwerte (Notiz 0060).
//!
//! Bis zum Einzug gibt es ihn nicht: Das Viertel rechnet ohne ihn, und nichts von ihm
//! läuft. Danach unterscheidet sich nur, was ihm gehört.

use super::till::Till;
use super::{Player, PlayerError, job};
use crate::ai::Location;
use crate::components::Needs;
use crate::rent;
use crate::status::{StatusSource, set_status};
use crate::world::SimWorld;
use bevy_ecs::prelude::*;
use city_content::{PlayerStartDef, Registry, overdue_since};
use city_core::ids::object_id;
use city_core::{AgentId, ContractId, ObjectId, PlaceId, SimTime};

impl SimWorld {
    /// Rechnet ohne Spieler bis `at` und lässt ihn dort einziehen. `progress` bekommt nach
    /// jedem Spieltag und beim Einzug den erreichten Stand.
    ///
    /// # Errors
    /// Wie [`SimWorld::spawn_player`], oder `at` ist schon vorbei.
    pub fn run_to_entry(
        &mut self,
        registry: &Registry,
        district: &str,
        start: &PlayerStartDef,
        at: SimTime,
        mut progress: impl FnMut(SimTime),
    ) -> Result<AgentId, PlayerError> {
        self.run_to_entry_with(registry, district, start, at, |sim, to| {
            sim.run_until(to, true);
            progress(sim.now());
        })
    }

    /// Wie [`SimWorld::run_to_entry`], aber `advance` rechnet selbst: Es bringt die Welt je
    /// Aufruf bis zur genannten Zeit. Der gemeinsame Startweg der Programme (`city_run`,
    /// Notiz 0088).
    ///
    /// # Errors
    /// Wie [`SimWorld::run_to_entry`].
    pub fn run_to_entry_with(
        &mut self,
        registry: &Registry,
        district: &str,
        start: &PlayerStartDef,
        at: SimTime,
        mut advance: impl FnMut(&mut SimWorld, SimTime),
    ) -> Result<AgentId, PlayerError> {
        if self.now() > at {
            return Err(PlayerError::Late {
                at,
                now: self.now(),
            });
        }
        while self.now() < at {
            let midnight = SimTime::at(self.now().day() + 1, 0, 0);
            advance(self, midnight.min(at));
        }
        self.spawn_player(registry, district, start)
    }
}

/// Zeile für das Terminal zum Stand `now` eines Vorlaufs bis `at`.
pub fn run_up_line(now: SimTime, at: SimTime) -> String {
    if now < at {
        format!("Vorlauf: Tag {} von {} fertig", now.day(), at.day() + 1)
    } else {
        format!(
            "Vorlauf fertig: Der Spieler beginnt an Tag {} um {:02}:{:02}",
            at.day() + 1,
            at.hour(),
            at.minute()
        )
    }
}

/// Aufgelöste Startwerte, vor der ersten Änderung der Welt geprüft.
pub(super) struct Resolved {
    place: Option<PlaceId>,
    till: Option<ObjectId>,
    /// Ein Raum des Betriebs, in dem er die Stelle hat.
    job: Option<PlaceId>,
    overdue_since: Option<SimTime>,
}

/// Prüft `start` für einen Einzug jetzt.
pub(super) fn resolve(
    registry: &Registry,
    district: &str,
    start: &PlayerStartDef,
    now: SimTime,
    has_rent: bool,
) -> Result<Resolved, PlayerError> {
    let invalid = |reason: String| PlayerError::Start(reason);
    if let Some(def) = registry.district(district) {
        start
            .check(registry, def, now)
            .map_err(|e| invalid(e.to_string()))?;
    }
    if start.arrears.is_some() && !has_rent {
        return Err(invalid("Rückstand ohne Mietvertrag".into()));
    }
    let layout = registry.district_layout(district);
    let till = start.till.as_deref();
    let till_place = till.and_then(|key| {
        let mut placed = layout?.placed_objects().iter();
        Some(placed.find(|o| o.key == key)?.place)
    });
    let place = (start.place.as_deref()).and_then(|key| layout?.place_id(key));
    let job = start.job.as_deref().and_then(|unit| {
        let layout = layout?;
        let of_unit = |&p: &PlaceId| {
            let meta = layout.place_meta(p);
            meta.is_some_and(|m| m.unit_id.as_deref() == Some(unit))
        };
        layout.place_ids().values().copied().find(of_unit)
    });
    let due = start.arrears.map(|_| start.dunning);
    Ok(Resolved {
        place: place.or(till_place),
        till: till.map(|key| object_id(district, key)),
        job,
        overdue_since: due.and_then(|stage| overdue_since(registry, now, stage)),
    })
}

/// Setzt Bedürfnisse, Effekte, Rückstand und Ort des eben eingezogenen Spielers.
pub(super) fn apply(
    world: &mut World,
    start: &PlayerStartDef,
    resolved: Resolved,
    contract: Option<ContractId>,
    now: SimTime,
) {
    let entity = world.resource::<Player>().entity;
    if let Some(mut needs) = world.get_mut::<Needs>(entity) {
        for (id, &value) in &start.needs {
            needs.values.insert(id.clone(), value);
        }
    }
    if let Some(place) = resolved.place {
        world.entity_mut(entity).insert(Location { place });
        crate::climate::refresh_agent(world, entity);
    }
    if let Some(till) = resolved.till {
        world.entity_mut(entity).insert(Till::new(till));
    }
    if let Some(place) = resolved.job {
        let id = world.resource::<Player>().id;
        job::start(world, id, entity, place);
    }
    for (id, &intensity) in &start.status {
        set_status(world, entity, id, intensity, StatusSource::Start);
    }
    if let (Some(contract), Some(arrears), Some(since)) =
        (contract, start.arrears, resolved.overdue_since)
    {
        rent::start_in_arrears(world, contract, arrears, start.dunning, since, now);
    }
}
