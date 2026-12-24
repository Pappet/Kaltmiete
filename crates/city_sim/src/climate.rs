//! Raumklima (Umsetzungsplan 2.7, Issue #53; Projektplan „Raumklima“,
//! „Raum-Eigenschaften“; Entscheidungsnotiz 0023).
//!
//! - **Temperatur je Ort** ([`RoomClimate`], nach `PlaceId` sortiert, im
//!   Hash). Innenräume starten beim Bevölkern mit `start_temp` aus
//!   `balance.ron`; Außenzonen und Außenwelt haben immer die
//!   Außentemperatur.
//! - **Außentemperatur:** feste Tageskurve aus `balance.ron`, ein Stützpunkt
//!   je volle Stunde, linear interpoliert. Die Jahreszeit wird im MVP nicht
//!   gelesen (Festlegung 24 aus #61).
//! - **Fortschreibung** alle 5 Spielminuten an absoluten Ticks
//!   ([`SimTime::NEEDS_PERIOD`]): Ein Raum nähert sich der Solltemperatur,
//!   wenn eine Heizquelle seiner Einheit läuft und nicht `broken` ist, sonst
//!   der Außentemperatur mit dem Wärmeverlust des Raums bzw. Gebäudes. Eine
//!   Heizquelle heizt alle Räume ihrer Einheit (Festlegung 31). Die
//!   Annäherung ist diskret exponentiell, `T += (Ziel − T) · Rate / 12`, ohne
//!   `exp`, damit sie auf jeder Plattform bitgleich ist.
//! - **Wirkung auf Agenten**, nur in Innenräumen: Komfort sinkt unter 16 °C
//!   stark, unter 18 °C leicht, als Abbauraten-Modifikator
//!   ([`crate::needs::NeedModifiers`]). Er wird beim Betreten eines Orts und
//!   nach jeder Fortschreibung neu bestimmt. Dazu zählt
//!   [`ClimateExposure`] die Zeit unter 16 °C und die Wachzeit unter 18 °C
//!   (für die Zufriedenheit; die Erkältung zählt selbst, [`crate::status`]).

use crate::ai::{Location, PlaceIndex};
use crate::determinism::StateHasher;
use crate::needs::{ModifierSource, RateModifier, set_rate_modifier};
use crate::objects::{ActiveInteraction, ObjectCatalog, ObjectState, SmartObject};
use crate::scheduler::AgentIndex;
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::{ClimateBalance, Registry, StateValue, UnitKind};
use city_core::{ObjectId, PlaceId, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Stabile ID des Bedürfnisses, auf das die Raumtemperatur wirkt.
pub const COMFORT_NEED: &str = "comfort";

/// Interaktions-Tag für Schlaf: Wer schläft, ist nicht wach (Wachzeit unter
/// 18 °C).
pub const SLEEP_TAG: &str = "sleep";

/// Raumklima-Abschnitt aus `balance.ron`.
#[derive(Resource, Clone, Debug, Default)]
pub struct ClimateRules(pub ClimateBalance);

impl ClimateRules {
    pub fn from_registry(registry: &Registry) -> Self {
        Self(registry.balance.climate.clone())
    }
}

/// Klima eines Orts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaceClimate {
    /// Innenraum (`PlaceCategory::Room`). Außenzonen und Außenwelt folgen
    /// immer der Außentemperatur und wirken nicht auf den Komfort.
    pub indoor: bool,
    /// Wärmeverlust ohne Heizung, Anteil der Differenz pro Spielstunde.
    pub heat_loss_per_hour: f32,
    /// Aktuelle Temperatur in °C.
    pub temp: f32,
}

/// Temperaturen aller Orte bevölkerter Viertel und die Außentemperatur.
/// Gehört zum Zustand; `heaters` und `apartments` sind daraus abgeleitete
/// Indizes und gehen nicht in den Hash.
#[derive(Resource, Clone, Debug, Default)]
pub struct RoomClimate {
    places: BTreeMap<PlaceId, PlaceClimate>,
    outside: f32,
    /// Heizquellen (Objekt-Tag `heating`), nach `ObjectId` sortiert.
    heaters: BTreeMap<ObjectId, Entity>,
    /// Räume je Wohnung, Schlüssel `<viertel>/<einheit>` (Report).
    apartments: BTreeMap<String, Vec<PlaceId>>,
}

impl RoomClimate {
    /// Temperatur eines Orts, `None` außerhalb bevölkerter Viertel.
    pub fn temperature(&self, place: PlaceId) -> Option<f32> {
        self.places.get(&place).map(|p| p.temp)
    }

    /// Klima eines Orts.
    pub fn place(&self, place: PlaceId) -> Option<&PlaceClimate> {
        self.places.get(&place)
    }

    /// Außentemperatur der letzten Fortschreibung.
    pub fn outside(&self) -> f32 {
        self.outside
    }

    /// Räume je Wohnung (`<viertel>/<einheit>`).
    pub fn apartments(&self) -> &BTreeMap<String, Vec<PlaceId>> {
        &self.apartments
    }

    /// Mittlere Temperatur der Räume einer Wohnung.
    pub fn apartment_temperature(&self, key: &str) -> Option<f32> {
        let rooms = self.apartments.get(key)?;
        let temps: Vec<f32> = rooms.iter().filter_map(|&p| self.temperature(p)).collect();
        (!temps.is_empty()).then(|| temps.iter().sum::<f32>() / temps.len() as f32)
    }

    /// Für den Speicherstand (Notiz 0051): Außentemperatur und Temperatur je
    /// Ort. Der Wärmeverlust kommt aus dem Content.
    pub(crate) fn saved(&self) -> (f32, BTreeMap<PlaceId, f32>) {
        let Self {
            places,
            outside,
            heaters: _,
            apartments: _,
        } = self;
        let temps = places.iter().map(|(&place, climate)| {
            let PlaceClimate {
                indoor: _,
                heat_loss_per_hour: _,
                temp,
            } = *climate;
            (place, temp)
        });
        (*outside, temps.collect())
    }

    /// Umkehrung von [`Self::saved`], nach [`init_district`].
    pub(crate) fn restore(&mut self, outside: f32, temps: &BTreeMap<PlaceId, f32>) {
        self.outside = outside;
        for (place, climate) in &mut self.places {
            if let Some(&temp) = temps.get(place) {
                climate.temp = temp;
            }
        }
    }

    pub(crate) fn register_heater(&mut self, id: ObjectId, entity: Entity) {
        self.heaters.insert(id, entity);
    }

    #[cfg(test)]
    pub(crate) fn heater_ids(&self) -> Vec<ObjectId> {
        self.heaters.keys().copied().collect()
    }

    pub(crate) fn remove_heater(&mut self, id: ObjectId) {
        self.heaters.remove(&id);
    }

    #[cfg(test)]
    pub(crate) fn set_temperature(&mut self, place: PlaceId, climate: PlaceClimate) {
        self.places.insert(place, climate);
    }

    fn hash_into(&self, h: &mut StateHasher) {
        h.write_f32(self.outside);
        h.write_u64(self.places.len() as u64);
        for (place, c) in &self.places {
            h.write_u64(u64::from(place.raw()));
            h.write_u64(u64::from(c.indoor));
            h.write_f32(c.heat_loss_per_hour);
            h.write_f32(c.temp);
        }
    }
}

/// Kälte-Exposition eines Agenten in Ticks, gezählt in Innenräumen je
/// 5-Minuten-Takt am Ort zum Taktzeitpunkt (Stichprobe, Notiz 0023). Gehört
/// zum Zustand; Grundlage für die Zufriedenheit. Die Erkältung nutzt sie nicht:
/// Ihr Zähler sinkt in Wärme und steht in [`crate::status::StatusEffects`].
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClimateExposure {
    /// Zeit in Räumen unter `cold_below` (16 °C).
    pub cold_ticks: u64,
    /// Wache Zeit in Räumen unter `cool_below` (18 °C).
    pub cool_awake_ticks: u64,
}

/// Außentemperatur zum Zeitpunkt `t`: Stützpunkt je volle Stunde, linear
/// interpoliert, unabhängig vom Spieltag. Nach dem letzten Stützpunkt geht es
/// zurück zum ersten.
pub fn outside_temperature(curve: &[f32], t: SimTime) -> f32 {
    if curve.is_empty() {
        return 0.0;
    }
    let tick = t.tick_of_day();
    let hour = (tick / SimTime::TICKS_PER_HOUR) as usize;
    let frac = (tick % SimTime::TICKS_PER_HOUR) as f32 / SimTime::TICKS_PER_HOUR as f32;
    let a = curve[hour % curve.len()];
    let b = curve[(hour + 1) % curve.len()];
    a + (b - a) * frac
}

/// Ein 5-Minuten-Schritt der Annäherung von `temp` an `toward` mit
/// `rate_per_hour` (Anteil der Differenz pro Spielstunde).
pub fn approach(temp: f32, toward: f32, rate_per_hour: f32) -> f32 {
    let share = rate_per_hour * (SimTime::NEEDS_PERIOD as f32 / SimTime::TICKS_PER_HOUR as f32);
    temp + (toward - temp) * share.clamp(0.0, 1.0)
}

/// Solltemperatur einer Heizquelle, wenn sie läuft (`on`) und nicht
/// `broken` ist; sonst `None`.
pub fn heating_target(state: &ObjectState) -> Option<f32> {
    if !state.flag("on") || state.flag("broken") {
        return None;
    }
    match state.values.get("target_temp") {
        Some(StateValue::Float(t)) => Some(*t),
        _ => None,
    }
}

/// Zusätzlicher Komfort-Abbau pro Spielstunde bei `temp` (Innenraum).
pub fn comfort_extra_decay(rules: &ClimateBalance, temp: f32) -> f32 {
    let c = &rules.comfort;
    if temp < c.cold_below {
        c.cold_decay_per_hour
    } else if temp < c.cool_below {
        c.cool_decay_per_hour
    } else {
        0.0
    }
}

/// Legt das Klima aller Orte des Viertels `district` an: Innenräume mit
/// `start_temp`, alle anderen mit der Außentemperatur. Wärmeverlust: Raum,
/// sonst Gebäude, sonst Standardwert aus `balance.ron`.
pub(crate) fn init_district(world: &mut World, registry: &Registry, district: &str) {
    let (Some(def), Some(layout)) = (
        registry.district(district),
        registry.district_layout(district),
    ) else {
        return;
    };
    let now = world.resource::<Clock>().now;
    let rules = world.resource::<ClimateRules>().0.clone();
    let outside = outside_temperature(&rules.outside_curve, now);
    let mut climate = world.resource_mut::<RoomClimate>();
    climate.outside = outside;
    for &place in layout.place_ids().values() {
        climate.places.insert(
            place,
            PlaceClimate {
                indoor: false,
                heat_loss_per_hour: 0.0,
                temp: outside,
            },
        );
    }
    for building in &def.buildings {
        for unit in &building.units {
            let mut rooms = Vec::new();
            for room in &unit.rooms {
                let Some(place) = layout.place_id(&room.id) else {
                    continue;
                };
                let heat_loss_per_hour = room
                    .heat_loss_per_hour
                    .or(building.heat_loss_per_hour)
                    .unwrap_or(rules.heat_loss_per_hour);
                climate.places.insert(
                    place,
                    PlaceClimate {
                        indoor: true,
                        heat_loss_per_hour,
                        temp: rules.start_temp,
                    },
                );
                rooms.push(place);
            }
            if unit.kind == UnitKind::Apartment {
                climate
                    .apartments
                    .insert(format!("{district}/{}", unit.id), rooms);
            }
        }
    }
}

/// Raumklima im 5-Minuten-Takt (`SimSet::Periodic`, absolute Ticks):
/// Temperaturen fortschreiben, dann je Agent nach `AgentId` Exposition
/// zählen und Abbauraten anpassen.
pub fn update_climate(world: &mut World) {
    let now = world.resource::<Clock>().now;
    if !now.is_aligned(SimTime::NEEDS_PERIOD) {
        return;
    }
    crate::trace_span!("climate");
    let rules = world.resource::<ClimateRules>().0.clone();
    let outside = outside_temperature(&rules.outside_curve, now);

    // Solltemperatur je Ort aus laufenden Heizquellen; bei mehreren in einer
    // Einheit gilt die mit der kleinsten `ObjectId`.
    let mut targets: BTreeMap<PlaceId, f32> = BTreeMap::new();
    {
        let climate = world.resource::<RoomClimate>();
        let places = world.resource::<PlaceIndex>();
        for &entity in climate.heaters.values() {
            let (Some(object), Some(state)) = (
                world.get::<SmartObject>(entity),
                world.get::<ObjectState>(entity),
            ) else {
                continue;
            };
            let Some(target) = heating_target(state) else {
                continue;
            };
            for place in places.places_in_unit(object.place) {
                targets.entry(place).or_insert(target);
            }
        }
    }
    {
        let mut climate = world.resource_mut::<RoomClimate>();
        climate.outside = outside;
        for (place, c) in climate.places.iter_mut() {
            c.temp = if !c.indoor {
                outside
            } else if let Some(&target) = targets.get(place) {
                approach(c.temp, target, rules.heating_rate_per_hour)
            } else {
                approach(c.temp, outside, c.heat_loss_per_hour)
            };
        }
    }

    let agents: Vec<Entity> = world.resource::<AgentIndex>().0.values().copied().collect();
    for entity in agents {
        count_exposure(world, entity, &rules);
        refresh_agent(world, entity);
    }
}

/// Temperatur am Ort des Agenten, wenn er in einem Innenraum ist.
pub(crate) fn indoor_temperature(world: &World, entity: Entity) -> Option<f32> {
    let place = world.get::<Location>(entity)?.place;
    world
        .resource::<RoomClimate>()
        .place(place)
        .filter(|c| c.indoor)
        .map(|c| c.temp)
}

/// Läuft gerade eine Interaktion mit dem Tag [`SLEEP_TAG`]?
pub(crate) fn is_asleep(world: &World, entity: Entity) -> bool {
    world
        .get::<ActiveInteraction>(entity)
        .and_then(|a| {
            world
                .resource::<ObjectCatalog>()
                .interactions
                .get(&a.interaction_id)
        })
        .is_some_and(|i| i.tags.iter().any(|t| t == SLEEP_TAG))
}

/// Zählt einen 5-Minuten-Takt Kälte-Exposition.
fn count_exposure(world: &mut World, entity: Entity, rules: &ClimateBalance) {
    let Some(temp) = indoor_temperature(world, entity) else {
        return;
    };
    let cold = temp < rules.comfort.cold_below;
    let cool = temp < rules.comfort.cool_below;
    if !cool {
        return;
    }
    let asleep = is_asleep(world, entity);
    let mut exposure = world
        .get::<ClimateExposure>(entity)
        .copied()
        .unwrap_or_default();
    if cold {
        exposure.cold_ticks += SimTime::NEEDS_PERIOD;
    }
    if !asleep {
        exposure.cool_awake_ticks += SimTime::NEEDS_PERIOD;
    }
    world.entity_mut(entity).insert(exposure);
}

/// Bestimmt den Komfort-Modifikator des Agenten aus der Temperatur seines
/// Orts neu (nur Innenräume). Aufgerufen beim Betreten eines Orts und nach
/// jeder Fortschreibung; ändert sich die Stufe nicht, passiert nichts.
pub(crate) fn refresh_agent(world: &mut World, entity: Entity) {
    let extra = indoor_temperature(world, entity).map_or(0.0, |t| {
        comfort_extra_decay(&world.resource::<ClimateRules>().0, t)
    });
    let modifier = if extra > 0.0 {
        BTreeMap::from([(COMFORT_NEED.to_owned(), RateModifier::extra(extra))])
    } else {
        BTreeMap::new()
    };
    set_rate_modifier(world, entity, ModifierSource::RoomClimate, modifier);
}

/// Schreibt Raumklima, Abbauraten-Modifikatoren und Kälte-Exposition aller
/// Agenten (nach `AgentId`) in den Hash.
pub(crate) fn hash_climate(world: &World, h: &mut StateHasher) {
    world.resource::<RoomClimate>().hash_into(h);
    let index = &world.resource::<AgentIndex>().0;
    h.write_u64(index.len() as u64);
    for (id, &entity) in index {
        h.write_u64(u64::from(id.raw()));
        match world.get::<crate::needs::NeedModifiers>(entity) {
            Some(m) => m.hash_into(h),
            None => h.write_u64(0),
        }
        let exposure = world
            .get::<ClimateExposure>(entity)
            .copied()
            .unwrap_or_default();
        h.write_u64(exposure.cold_ticks);
        h.write_u64(exposure.cool_awake_ticks);
    }
}

#[cfg(test)]
mod tests;
