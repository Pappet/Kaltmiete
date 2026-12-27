//! Zugang des Spielers je Tür (Issue #123, Notiz 0043). Nur lesend.
//!
//! Die Regel selbst steht in `DistrictLayout::can_enter_from`, den Kontext baut
//! dieselbe Funktion wie für Bewohner; den des Spielers liefert
//! `SimWorld::player_access`. Hier kommt nur dazu, was ohne Agenten gilt
//! ([`visitor_access`]), und dass keine Tür einsperrt.

use bevy_ecs::world::World;
use city_content::{AccessContext, DistrictDef, DistrictLayout};
use city_core::PlaceId;
use std::collections::BTreeSet;

use crate::ai::{PlaceIndex, access_context};
use crate::business::CustomerHoursView;
use crate::execution::PlaceLocks;
use crate::world::Clock;

/// Zugang ohne Wohnung, Rolle und Auftrag zur jetzigen Zeit, mit Sperren und
/// Kundenfenstern: für jemanden, der hier nicht (mehr) wohnt. Ohne Wohnung steht ihm
/// die Notunterkunft offen.
pub fn visitor_access(world: &World) -> AccessContext {
    AccessContext {
        time: Some(world.resource::<Clock>().now),
        ..access_context(
            world.resource::<PlaceIndex>(),
            world.resource::<PlaceLocks>(),
            world.resource::<CustomerHoursView>(),
            None,
            None,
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
/// hinaus. Aus Wohnungen und Personalräumen lässt ihn schon die Regel selbst
/// hinaus (Issue #189).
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
    let (_, unit) = def.player_unit()?;
    layout.place_id(&unit.rooms.first()?.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SimWorld;
    use city_content::{PlayerStartDef, Registry};
    use city_core::SimTime;

    fn mini() -> (Registry, SimWorld) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let registry = Registry::load_dir(dir).unwrap();
        let mut sim = SimWorld::new(1, &registry);
        sim.populate_district(&registry, "mini").unwrap();
        (registry, sim)
    }

    /// Besuch kommt in keine Wohnung, aber hinaus.
    #[test]
    fn besuch_ohne_wohnung() {
        let (registry, sim) = mini();
        let layout = registry.district_layout("mini").unwrap();
        let place = |key| layout.place_id(key).unwrap();
        let ctx = visitor_access(sim.world());
        assert_eq!(ctx.time, Some(SimTime::ZERO));
        assert!(ctx.household_units.is_empty());
        let hall = place("a_stairs_0");
        for home in ["a_flat_1_living", "a_flat_2_room"].map(place) {
            assert!(door_blocked(layout, hall, home, &ctx), "hinein");
            assert!(!door_blocked(layout, home, hall, &ctx), "hinaus");
        }
        assert!(!door_blocked(layout, hall, place("sidewalk_a"), &ctx));
        let (hall, dorm) = (place("community_hall"), place("shelter_dorm"));
        assert!(!door_blocked(layout, hall, dorm, &ctx), "Notunterkunft");
    }

    /// Eine Sperre auf der eigenen Wohnung hält draußen, aber nicht drinnen.
    #[test]
    fn gesperrte_wohnung_laesst_hinaus() {
        let (registry, mut sim) = mini();
        let layout = registry.district_layout("mini").unwrap();
        sim.spawn_player(&registry, "mini", &PlayerStartDef::default())
            .unwrap();
        let home = player_home(registry.district("mini").unwrap(), layout).unwrap();
        assert_eq!(layout.place_key(home), Some("a_flat_2_room"));
        let hall = layout.place_id("a_stairs_0").unwrap();
        for locked in [false, true, false] {
            sim.set_place_locked(home, locked);
            let ctx = sim.player_access().unwrap();
            assert_eq!(ctx.time, Some(SimTime::ZERO));
            assert_eq!(door_blocked(layout, hall, home, &ctx), locked, "hinein");
            assert!(!door_blocked(layout, home, hall, &ctx), "hinaus");
        }
    }
}
