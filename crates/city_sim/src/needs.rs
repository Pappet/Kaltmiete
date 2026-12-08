use crate::components::Needs;
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_core::SimTime;
use std::collections::BTreeMap;

/// Abbauraten pro Spielstunde, aus der Content-Registry übernommen.
#[derive(Resource, Clone, Debug, Default)]
pub struct NeedRates(pub BTreeMap<String, f32>);

/// Bedürfnisse alle 5 Spielminuten abbauen. Entity-lokal, daher parallel erlaubt.
/// Läuft nur auf absolut ausgerichteten Ticks, damit der Ereignissprung
/// denselben Zustand erzeugt wie ein Lauf ohne Sprung.
pub fn decay_needs(clock: Res<Clock>, rates: Res<NeedRates>, mut query: Query<&mut Needs>) {
    if !clock.now.is_aligned(SimTime::NEEDS_PERIOD) {
        return;
    }
    let fraction_of_hour = SimTime::NEEDS_PERIOD as f32 / SimTime::TICKS_PER_HOUR as f32;
    query.par_iter_mut().for_each(|mut needs| {
        for (id, value) in needs.values.iter_mut() {
            let rate = rates.0.get(id).copied().unwrap_or(0.0);
            *value = (*value - rate * fraction_of_hour).clamp(0.0, 100.0);
        }
    });
}
