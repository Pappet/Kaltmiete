//! Schichtmaterial auf den Flächen draußen (Notiz 0069): Straße, Gehweg, Fassaden, Dächer.
//!
//! Die Graubox bleibt, wie sie ist. Hier steht nur, welche ihrer Flächen welche Baufläche
//! bekommt, wie große Flächen geteilt werden und wo in der Umgebung Wasser, Schmutz und
//! Verschleiß herkommen: aus Fenstern, Türen, Dachkanten und Mülltonnen des Grundrisses.

use std::collections::BTreeMap;

use bevy::prelude::*;
use city_content::materials::DistrictFinish;
use city_content::{DistrictDef, OutdoorZoneKind};
use city_graybox::coords::{floor_elevation_mm, mm_to_meters};
use city_graybox::lit::{Facing, LitFace};
use city_graybox::walls::WALL_THICKNESS_MM;
use city_graybox::{BoxKind, Edge, Furnishing, GrayBox, Graybox, PlanRect, Space, WallAxis};
use city_materials::{Kind, Layered, Source};

use crate::graybox::Look;

/// Umriss jedes Hauses mit seinen Wänden.
pub fn hulls(gb: &Graybox) -> BTreeMap<String, PlanRect> {
    let mut out: BTreeMap<String, PlanRect> = BTreeMap::new();
    for b in gb.boxes.iter().filter(|b| b.kind == BoxKind::Wall) {
        if let Some(name) = &b.building {
            out.entry(name.clone())
                .and_modify(|r| *r = r.union_bounds(&b.plan()))
                .or_insert_with(|| b.plan());
        }
    }
    out
}

/// Darstellungsart und Stück einer Fläche. Je Mesh wirken nur begrenzt viele Quellen,
/// deshalb hat jede Hausseite und jede Außenzone ihr eigenes. Laibungen gehören zu der
/// Seite, in der ihr Fenster sitzt.
pub fn split(
    look: Look,
    b: &GrayBox,
    face: &LitFace,
    hulls: &BTreeMap<String, PlanRect>,
) -> (Look, u32) {
    match look {
        Look::Street | Look::Sidewalk => (look, b.place.map_or(0, |p| p.0)),
        Look::Wall | Look::Filler
            if face.place.is_none() && !matches!(face.facing, Facing::Up | Facing::Down) =>
        {
            let hull = b.building.as_ref().and_then(|name| hulls.get(name));
            let side = hull.map_or(0, |hull| {
                let mid = |k: usize| i32::midpoint(face.quad[0][k], face.quad[2][k]);
                let (x, y) = (mid(0), mid(2));
                let gaps = [x - hull.x0, hull.x1 - x, y - hull.y0, hull.y1 - y];
                (0..4).min_by_key(|&i| gaps[i as usize]).unwrap_or(0)
            });
            (Look::Facade, side)
        }
        _ => (look, 0),
    }
}

/// Schichtmaterial für eine Darstellungsart; `None` bleibt einfarbig.
pub fn layered(
    finish: &DistrictFinish,
    def: &DistrictDef,
    building: Option<&str>,
    look: Look,
) -> Option<Layered> {
    // Jedes Haus hat sein eigenes Zufallsmuster, über alle Stockwerke dasselbe.
    let house = def
        .buildings
        .iter()
        .position(|b| Some(b.id.as_str()) == building)
        .unwrap_or(0);
    let (surface, condition) = match look {
        Look::Street => &finish.street,
        Look::Sidewalk => &finish.sidewalk,
        Look::Roof => &finish.roof,
        Look::Facade => finish.facades.get(house % finish.facades.len().max(1))?,
        _ => return None,
    };
    let kind = Kind::Surface(surface.clone());
    Some(Layered::new(kind, *condition, house as u16 + 1))
}

/// Quader in ganzen Millimetern als Quelle.
fn source(kind: &str, plan: PlanRect, y0: i32, y1: i32) -> Source {
    Source {
        kind: kind.into(),
        min: Vec3::from([plan.x0, y0, plan.y0].map(mm_to_meters)),
        max: Vec3::from([plan.x1, y1, plan.y1].map(mm_to_meters)),
    }
}

/// Streifen um eine Kante.
fn strip(edge: &Edge, half: i32) -> PlanRect {
    match edge.axis {
        WallAxis::AlongX => PlanRect::new(edge.from, edge.line - half, edge.to, edge.line + half),
        WallAxis::AlongZ => PlanRect::new(edge.line - half, edge.from, edge.line + half, edge.to),
    }
}

/// Alles in der Umgebung, das auf die Flächen wirkt.
pub fn sources(
    def: &DistrictDef,
    gb: &Graybox,
    spaces: &[Space],
    furnishing: &Furnishing,
) -> Vec<Source> {
    let wall = WALL_THICKNESS_MM / 2;
    let mut out = Vec::new();
    for w in &gb.windows {
        let y = floor_elevation_mm(w.floor) + w.sill_mm;
        out.push(source("window_sill", strip(&w.edge, wall), y - 20, y));
    }
    let outdoor = |place| spaces.iter().any(|s| s.place == place && s.is_outdoor());
    for o in &gb.openings {
        if outdoor(o.a) != outdoor(o.b) {
            let y = floor_elevation_mm(o.floor);
            out.push(source("doorstep", strip(&o.edge, wall), y - 50, y + 50));
        }
    }
    let hulls = hulls(gb);
    for hull in hulls.values() {
        out.push(source("wall_base", *hull, -50, 0));
        out.push(source("roof_drip", hull.grow(50), -50, 0));
    }
    for roof in gb.boxes.iter().filter(|b| b.kind == BoxKind::Roof) {
        let Some(hull) = roof.building.as_ref().and_then(|name| hulls.get(name)) else {
            continue;
        };
        let y = roof.min_mm[1];
        out.push(source("roof_edge", *hull, y - 20, y));
        for (x, z) in [
            (hull.x0, hull.y0),
            (hull.x1, hull.y0),
            (hull.x0, hull.y1),
            (hull.x1, hull.y1),
        ] {
            out.push(source("wall_corner", PlanRect::new(x, z, x, z), 0, y));
        }
    }
    let zones = |kind: OutdoorZoneKind| {
        let of_kind = def.outdoor.iter().filter(move |z| z.kind == kind);
        of_kind.map(|z| PlanRect::from_grid(&z.rect))
    };
    for walk in zones(OutdoorZoneKind::Sidewalk) {
        for street in zones(OutdoorZoneKind::Street) {
            for edge in city_graybox::walls::shared_edges(&walk, &street) {
                out.push(source("gutter", strip(&edge, 60), -50, 0));
            }
        }
    }
    for p in &furnishing.placements {
        if let Some(plan) = p.footprint.filter(|_| p.object_type == "trash_bin") {
            let y = floor_elevation_mm(p.floor);
            out.push(source("trash_bin", plan, y, y + p.height_mm));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use city_content::materials::MaterialsDef;

    use super::*;

    fn finish() -> MaterialsDef {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        MaterialsDef::load(root.join("assets/materials/materials.ron")).unwrap()
    }

    #[test]
    fn only_outdoor_faces_get_layers() {
        let reg = crate::walk_tests::registry();
        let def = reg.district("mini").unwrap();
        let of = |look| layered(&finish().district, def, Some("house_a"), look);
        for look in [Look::Street, Look::Sidewalk, Look::Roof, Look::Facade] {
            assert!(of(look).is_some(), "{look:?}");
        }
        for look in [Look::Wall, Look::Floor, Look::Ceiling, Look::Glass] {
            assert!(of(look).is_none(), "{look:?}");
        }
    }

    /// Wände drinnen bleiben, wie sie sind; jede Fläche nach draußen ist Fassade ihrer
    /// Hausseite.
    #[test]
    fn walls_split_into_inside_and_four_sides() {
        let reg = crate::walk_tests::registry();
        let (gb, _) = city_graybox::furnish_registry(&reg, "mini").unwrap();
        let hulls = hulls(&gb);
        let layout = reg.district_layout("mini").unwrap();
        let spaces = city_graybox::spaces(reg.district("mini").unwrap(), layout).0;
        let mut sides = BTreeSet::new();
        for b in gb.boxes.iter().filter(|b| b.kind == BoxKind::Wall) {
            for face in city_graybox::lit_faces(b, &spaces) {
                let (look, side) = split(Look::Wall, b, &face, &hulls);
                let level = matches!(face.facing, Facing::Up | Facing::Down);
                assert_eq!(look == Look::Facade, face.place.is_none() && !level);
                if look == Look::Facade {
                    sides.insert((b.building.clone(), side));
                }
            }
        }
        assert_eq!(sides.len(), hulls.len() * 4);
    }

    /// Jede Quelle steht in der Datei, und jedes Fenster und jede Tonne ist eine.
    #[test]
    fn sources_come_from_the_plan() {
        let reg = crate::walk_tests::registry();
        let def = reg.district("mini").unwrap();
        let (gb, furnishing) = city_graybox::furnish_registry(&reg, "mini").unwrap();
        let spaces = city_graybox::spaces(def, reg.district_layout("mini").unwrap()).0;
        let sources = sources(def, &gb, &spaces, &furnishing);
        let known = finish().sources;
        assert!(sources.iter().all(|s| known.contains_key(&s.kind)));
        assert!(sources.iter().all(|s| s.min.cmple(s.max).all()));
        let count = |kind: &str| sources.iter().filter(|s| s.kind == kind).count();
        assert_eq!(count("window_sill"), gb.windows.len());
        let bins = furnishing.placements.iter();
        let bins = bins.filter(|p| p.object_type == "trash_bin").count();
        assert!(bins > 0 && count("trash_bin") == bins);
        for kind in [
            "doorstep",
            "gutter",
            "wall_base",
            "roof_edge",
            "wall_corner",
        ] {
            assert!(count(kind) > 0, "{kind}");
        }
    }
}
