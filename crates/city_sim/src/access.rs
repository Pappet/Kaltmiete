//! Zugang eines Haushalts je Tür (Issue #123, Notiz 0043). Nur lesend.
//!
//! Die Regel selbst steht in `DistrictLayout::can_enter_from`, den Kontext baut
//! dieselbe Funktion wie für Bewohner. Hier kommt nur dazu, was der Spieler
//! braucht, solange er kein Agent ist: seine Wohnung als Haushalt, und dass ihn
//! keine Tür einsperrt.

use bevy_ecs::world::World;
use city_content::{AccessContext, DistrictDef, DistrictLayout, Occupancy};
use city_core::PlaceId;
use std::collections::BTreeSet;

use crate::ai::{KnownPlaces, PlaceIndex, access_context};
use crate::business::CustomerHoursView;
use crate::execution::PlaceLocks;
use crate::world::Clock;

/// Zugang eines Haushalts mit der Wohnung `home` zur jetzigen Zeit: ohne Rolle und
/// ohne Auftrag, mit Sperren und Kundenfenstern.
///
/// `home_lacking` bleibt leer, denn einen Haushalt mit Möbeln gibt es dazu nicht:
/// Die Notunterkunft bleibt zu, auch wenn das Bett ausfällt.
pub fn household_access(world: &World, home: PlaceId) -> AccessContext {
    let known = KnownPlaces {
        home: Some(home),
        ..KnownPlaces::default()
    };
    AccessContext {
        time: Some(world.resource::<Clock>().now),
        ..access_context(
            world.resource::<PlaceIndex>(),
            world.resource::<PlaceLocks>(),
            world.resource::<CustomerHoursView>(),
            None,
            Some(&known),
            None,
            BTreeSet::new(),
            &[],
        )
    }
}

/// Sperrt die Tür jemanden, der von `from` nach `to` will?
///
/// Nur, wenn er `to` nicht betreten darf **und** in `from` sein darf. Wer an einem
/// Ort steht, den er zu keiner Uhrzeit betreten dürfte, kommt durch jede Tür
/// hinaus. Sonst säße er im Personalraum hinter der Backstube fest: Beide sind nur
/// für Personal.
pub fn door_blocked(
    layout: &DistrictLayout,
    from: PlaceId,
    to: PlaceId,
    ctx: &AccessContext,
) -> bool {
    !layout.can_enter_from(from, to, ctx) && {
        let anytime = AccessContext {
            time: None,
            inside: None,
            ..ctx.clone()
        };
        layout.can_enter(from, &anytime)
    }
}

/// Erster Raum der Startwohnung des Spielers.
pub fn player_home(def: &DistrictDef, layout: &DistrictLayout) -> Option<PlaceId> {
    let units = def.buildings.iter().flat_map(|b| &b.units);
    let mut homes = units.filter(|u| u.occupancy == Some(Occupancy::Player));
    layout.place_id(&homes.next()?.rooms.first()?.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SimWorld;
    use city_content::Registry;
    use city_core::SimTime;

    fn mini() -> (Registry, SimWorld) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let registry = Registry::load_dir(dir).unwrap();
        let mut sim = SimWorld::new(1, &registry);
        sim.populate_district(&registry, "mini").unwrap();
        (registry, sim)
    }

    /// Eine Sperre auf der eigenen Wohnung hält draußen, aber nicht drinnen.
    #[test]
    fn gesperrte_wohnung_laesst_hinaus() {
        let (registry, mut sim) = mini();
        let layout = registry.district_layout("mini").unwrap();
        let home = player_home(registry.district("mini").unwrap(), layout).unwrap();
        assert_eq!(layout.place_key(home), Some("a_flat_2_room"));
        let hall = layout.place_id("a_stairs_0").unwrap();
        for locked in [false, true, false] {
            sim.set_place_locked(home, locked);
            let ctx = household_access(sim.world(), home);
            assert_eq!(ctx.time, Some(SimTime::ZERO));
            assert_eq!(door_blocked(layout, hall, home, &ctx), locked, "hinein");
            assert!(!door_blocked(layout, home, hall, &ctx), "hinaus");
        }
    }
}
