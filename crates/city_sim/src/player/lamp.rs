//! Lampen, die der Spieler am Schalter gestellt hat (Issue #247, Notiz 0068).
//!
//! Wo Bewohner Licht machen, folgt aus dem Zustand und steht nirgends; die Regel dafür
//! liegt bei der Ansicht (`city_scene::light`). Hier steht nur, was der Spieler von Hand
//! verstellt hat. Ohne Spieler ist die Liste leer, und kein Hash ändert sich.
//!
//! Seine Stellung gilt, bis ein Bewohner im selben Raum kommt, geht, einschläft oder
//! aufwacht: Dann schaltet der Bewohner wieder selbst ([`settle`]). Geht der letzte,
//! während der Spieler noch da ist, bleibt die Lampe, wie der Spieler sie gestellt hat.
//! Der Autopilot zählt als Bewohner.

use super::{Player, by_hand, place_of};
use crate::ai::{Location, PlaceIndex};
use crate::climate::is_asleep;
use crate::determinism::StateHasher;
use crate::execution::CurrentTask;
use crate::intents::SimInputs;
use crate::scheduler::AgentIndex;
use crate::world::SimWorld;
use bevy_ecs::prelude::*;
use city_content::LampControl;
use city_core::geom::world_to_mm;
use city_core::{AgentId, PlaceId, SimTime};
use city_nav::motion::place_at;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Zu diesen Stunden brennt beim Einzug kein Licht: Durch die Fenster kommt genug.
const BRIGHT_HOURS: std::ops::Range<u64> = 8..16;

/// Lampen, die der Spieler gestellt hat, nach Ort. Zustand; leer nicht im Hash.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandLamps(pub(crate) BTreeMap<PlaceId, HandLamp>);

/// Eine gestellte Lampe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandLamp {
    pub(crate) on: bool,
    /// Wache Bewohner im Raum, nach ID. Ändert sich das, schalten sie wieder selbst.
    pub(crate) users: Vec<AgentId>,
}

/// Griffe an den Schalter in diesem Tick: Orts-ID und Stellung. [`switch`] leert sie.
#[derive(Resource, Clone, Debug, Default)]
pub struct SwitchRequests(pub(crate) Vec<(String, bool)>);

impl HandLamps {
    pub(crate) fn hash_into(&self, h: &mut StateHasher) {
        if self.0.is_empty() {
            return;
        }
        h.write_str("hand_lamps");
        h.write_u64(self.0.len() as u64);
        for (place, lamp) in &self.0 {
            h.write_u64(u64::from(place.raw()));
            h.write_u64(u64::from(lamp.on));
            h.write_u64(lamp.users.len() as u64);
            for user in &lamp.users {
                h.write_u64(u64::from(user.raw()));
            }
        }
    }
}

/// Ort, an dem der Spieler steht: nach seiner Pose, ohne sie nach seinem Agenten. Auch nach
/// einer Räumung, solange er zu Fuß unterwegs ist.
pub(crate) fn standing(world: &World) -> Option<PlaceId> {
    let player = world.get_resource::<Player>()?;
    let pose = world.resource::<SimInputs>().player_pose;
    pose.and_then(|p| place_at(world_to_mm(p.position), player.boxes.iter().copied()))
        .or_else(|| place_of(world, player.entity))
}

/// Darf der Spieler von `here` aus die Lampe in `place` schalten? Ein Raum weiter zählt mit:
/// Wer in der Tür steht, erreicht den Schalter daneben.
fn reaches(world: &World, here: PlaceId, place: PlaceId) -> bool {
    let places = world.resource::<PlaceIndex>();
    let switched = (places.meta(place)).is_some_and(|m| m.lamp() == Some(LampControl::Switch));
    let next_door = || {
        let layout = places.layout_of(here);
        layout.is_some_and(|l| l.graph().neighbors(here).iter().any(|e| e.to == place))
    };
    switched && (here == place || next_door())
}

/// Führt die Griffe dieses Ticks aus. Was der Spieler nicht erreicht, verfällt.
pub(crate) fn switch(world: &mut World) {
    if world.resource::<SwitchRequests>().0.is_empty() {
        return;
    }
    let requests = std::mem::take(&mut world.resource_mut::<SwitchRequests>().0);
    let Some(here) = standing(world) else {
        return;
    };
    for (key, on) in requests {
        let Some(place) = world.resource::<PlaceIndex>().place_id(&key) else {
            continue;
        };
        if reaches(world, here, place) {
            set(world, place, on);
        }
    }
}

/// Stellt die Lampe in `place`.
fn set(world: &mut World, place: PlaceId, on: bool) {
    let users = users(world, |p| p == place).remove(&place);
    let lamp = HandLamp {
        on,
        users: users.unwrap_or_default(),
    };
    world.resource_mut::<HandLamps>().0.insert(place, lamp);
}

/// Licht in der Wohnung beim Einzug im Dunkeln: Sonst begänne das Spiel um 07:00 mit der
/// Suche nach dem Schalter. Vorläufig, Frage an Peter.
pub(crate) fn light_home(world: &mut World, home: PlaceId, now: SimTime) {
    let entity = world.resource::<Player>().entity;
    if place_of(world, entity) == Some(home) && !BRIGHT_HOURS.contains(&now.hour()) {
        set(world, home, true);
    }
}

/// Wache Bewohner an Orten, die `wanted` nennt. Wer unterwegs ist, zählt nicht: Er geht
/// nur hindurch oder ist schon am Gehen. Den Spieler gibt es hier nur im Autopilot.
fn users(world: &World, wanted: impl Fn(PlaceId) -> bool) -> BTreeMap<PlaceId, Vec<AgentId>> {
    let mut out: BTreeMap<PlaceId, Vec<AgentId>> = BTreeMap::new();
    for (&id, &entity) in &world.resource::<AgentIndex>().0 {
        let Some(place) = world.get::<Location>(entity).map(|l| l.place) else {
            continue;
        };
        let leaves = || {
            let task = world.get::<CurrentTask>(entity);
            task.is_some_and(CurrentTask::is_travelling)
        };
        if wanted(place) && !leaves() && !by_hand(world, entity) && !is_asleep(world, entity) {
            out.entry(place).or_default().push(id);
        }
    }
    out
}

/// Letzter Blick des Ticks: Wo ein Bewohner kam, ging, einschlief oder aufwachte, gilt die
/// Stellung des Spielers nicht mehr.
pub(crate) fn settle(world: &mut World) {
    if world.resource::<HandLamps>().0.is_empty() {
        return;
    }
    let lamps = std::mem::take(&mut world.resource_mut::<HandLamps>().0);
    let mut now = users(world, |p| lamps.contains_key(&p));
    let player = world.get_resource::<Player>().map(|p| p.entity);
    let here = player
        .filter(|&e| by_hand(world, e))
        .and_then(|_| standing(world));
    let kept = lamps.into_iter().filter_map(|(place, mut lamp)| {
        let users = now.remove(&place).unwrap_or_default();
        if users != lamp.users {
            // Der letzte macht nicht aus, solange der Spieler noch da ist.
            if !(users.is_empty() && lamp.on && here == Some(place)) {
                return None;
            }
            lamp.users = users;
        }
        Some((place, lamp))
    });
    world.resource_mut::<HandLamps>().0 = kept.collect();
}

impl SimWorld {
    /// Stellung, die der Spieler der Lampe in `place` gegeben hat. `None`: Dort schalten die
    /// Bewohner.
    pub fn lamp_by_hand(&self, place: PlaceId) -> Option<bool> {
        let lamps = &self.world().resource::<HandLamps>().0;
        lamps.get(&place).map(|l| l.on)
    }

    /// Schläft der Spieler?
    pub fn player_sleeps(&self) -> bool {
        let player = self.world().get_resource::<Player>();
        player.is_some_and(|p| is_asleep(self.world(), p.entity))
    }
}

#[cfg(test)]
mod tests;
