//! [`nav_geometry`]: Nav-Geometrie eines Viertels für die Simulation
//! (Aufgabe 3.4). Die Typen liegen in `city_nav::geometry`, damit `city_sim`
//! nicht von `city_graybox` abhängt; der Aufrufer erzeugt sie hier und reicht
//! sie weiter.

use crate::coords::{floor_elevation_mm, mm_to_meters};
use crate::nav::nav_input;
use crate::placement::{Furnishing, furnish_registry};
use crate::{Graybox, PlanRect, spaces};
use city_content::{DistrictDef, DistrictLayout, Registry, SlotPose};
use city_core::PlaceId;
use city_nav::geometry::{NavGeoTile, NavGeometry, NavPlace, NavSlot, NavSlotPose};
use city_nav::motion::{PlaceRect, PortalOption, cheapest_portal};
use city_nav::{AgentShape, NavSettings, TileId};
use std::collections::BTreeMap;

const fn rect_mm(r: &PlanRect) -> [i32; 4] {
    [r.x0, r.y0, r.x1, r.y1]
}

const fn slot_pose(pose: SlotPose) -> NavSlotPose {
    match pose {
        SlotPose::Lie => NavSlotPose::Lie,
        SlotPose::Sit => NavSlotPose::Sit,
        SlotPose::Stand => NavSlotPose::Stand,
        SlotPose::Kneel => NavSlotPose::Kneel,
    }
}

/// Portal je gerichtetem Ortspaar mit Rechtecken: das billigste nach
/// [`cheapest_portal`], mit denselben Eingaben wie `city_scene::SceneLayout`
/// (LOD 2) und damit wie die Kante des Ortsgraphen.
fn pair_portals(
    def: &DistrictDef,
    layout: &DistrictLayout,
    rects: &BTreeMap<PlaceId, PlaceRect>,
) -> Vec<((PlaceId, PlaceId), usize)> {
    let mut candidates: BTreeMap<(PlaceId, PlaceId), Vec<PortalOption>> = BTreeMap::new();
    for (index, portal) in def.portals.iter().enumerate() {
        let (Some(a), Some(b)) = (layout.place_id(&portal.a), layout.place_id(&portal.b)) else {
            continue;
        };
        if rects.contains_key(&a) && rects.contains_key(&b) {
            candidates
                .entry((a.min(b), a.max(b)))
                .or_default()
                .push(PortalOption {
                    index,
                    kind: portal.kind.edge_kind(),
                    position: portal.position,
                });
        }
    }
    let mut pairs = Vec::new();
    for ((a, b), options) in candidates {
        if let Some((o, _)) = cheapest_portal(&rects[&a], &rects[&b], options) {
            pairs.push(((a, b), o.index));
            pairs.push(((b, a), o.index));
        }
    }
    pairs.sort_unstable();
    pairs
}

/// [`nav_geometry`] eines geladenen Viertels mit seinen Möbeln. `None`, wenn es
/// das Viertel nicht gibt.
pub fn registry_nav_geometry(registry: &Registry, district: &str) -> Option<NavGeometry> {
    let (gb, furn) = furnish_registry(registry, district)?;
    Some(nav_geometry(
        registry.district(district)?,
        registry.district_layout(district)?,
        &gb,
        &furn,
    ))
}

/// Nav-Geometrie eines Viertels: Kacheln und Portale aus [`nav_input`],
/// Rechtecke mit den Treppen als gesperrten Flächen, Portalwahl je Ortspaar
/// und alle Slots aus `furn`. Einstellungen und Agentenmaße sind die
/// Vorgaben aus [`NavSettings`].
pub fn nav_geometry(
    def: &DistrictDef,
    layout: &DistrictLayout,
    gb: &Graybox,
    furn: &Furnishing,
) -> NavGeometry {
    let settings = NavSettings::default();
    let agent = AgentShape {
        radius: settings.agent_radius,
        height: settings.agent_height,
    };
    let input = nav_input(def, layout, gb, furn);
    let tiles = input
        .tiles
        .into_iter()
        .map(|t| NavGeoTile {
            tile: t.tile,
            place: t.place,
            input: t.input,
        })
        .collect();

    let (mut all, _) = spaces(def, layout);
    all.sort_by_key(|s| s.place);
    let rects = all
        .iter()
        .map(|s| {
            let [x0, z0, x1, z1] = rect_mm(&s.rect).map(mm_to_meters);
            (s.place, PlaceRect::new(x0, z0, x1, z1, s.floor))
        })
        .collect();
    let places = all
        .iter()
        .map(|s| {
            let mut blocked_mm: Vec<[i32; 4]> = gb
                .stairs
                .iter()
                .filter(|st| st.lower == s.place || st.upper == s.place)
                .map(|st| rect_mm(&st.footprint))
                .collect();
            blocked_mm.sort_unstable();
            blocked_mm.dedup();
            NavPlace {
                place: s.place,
                tile: TileId(s.place.raw()),
                rect_mm: rect_mm(&s.rect),
                floor: s.floor,
                floor_mm: floor_elevation_mm(s.floor),
                blocked_mm,
            }
        })
        .collect();

    let mut slots: Vec<NavSlot> = furn
        .placements
        .iter()
        .flat_map(|p| {
            p.slots.iter().map(|s| NavSlot {
                district: def.id.clone(),
                object_key: p.object.clone(),
                slot: s.slot.clone(),
                place: p.place,
                point_mm: s.point_mm,
                yaw_cdeg: s.yaw_cdeg,
                access_mm: s.access_mm.clone(),
                pose: slot_pose(s.pose),
            })
        })
        .collect();
    slots.sort_by(|a, b| {
        (&a.district, &a.object_key, &a.slot).cmp(&(&b.district, &b.object_key, &b.slot))
    });

    NavGeometry {
        settings,
        agent,
        tiles,
        places,
        portals: input.portals,
        pair_portal: pair_portals(def, layout, &rects),
        slots,
    }
}
