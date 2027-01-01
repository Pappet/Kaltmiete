//! Schichtmaterial auf den Flächen der Graubox (Notiz 0069), draußen und drinnen.
//!
//! Die Graubox bleibt, wie sie ist. Hier steht nur, welche ihrer Flächen welche Baufläche
//! bekommt, wie große Flächen geteilt werden und wo in der Umgebung Wasser, Schmutz und
//! Verschleiß herkommen: aus Fenstern, Türen, Dachkanten und Einrichtung des Grundrisses.

use std::collections::BTreeMap;

use bevy::prelude::*;
use city_content::materials::{DistrictFinish, Finish, SourceDef, WallFinish};
use city_content::{DistrictDef, DistrictLayout, OutdoorZoneKind};
use city_core::PlaceId;
use city_graybox::coords::{floor_elevation_mm, mm_to_meters};
use city_graybox::lit::{Facing, LitFace};
use city_graybox::walls::WALL_THICKNESS_MM;
use city_graybox::{
    BoxKind, CLEAR_HEIGHT_MM, Edge, Furnishing, GrayBox, Graybox, PlanRect, Space, WallAxis,
};
use city_materials::{Kind, Layered, Source, Zone};

use crate::graybox::Look;

/// Stück, in das eine Darstellungsart geteilt wird, jedes mit eigenem Mesh. Je Mesh wirken
/// nur begrenzt viele Quellen, und jeder Raum hat seine eigene Baufläche.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Piece {
    #[default]
    Whole,
    /// Seite eines Hauses, 0 bis 3.
    Side(usize),
    /// Raum oder Außenzone.
    Place(PlaceId),
    /// Sockel der Wände eines Raums.
    Dado(PlaceId),
}

/// Das Gelände ist zu groß für einzelne Quellen.
const NO_SOURCES: Zone = Zone(u32::MAX);
const OUTSIDE: Zone = Zone(0);

fn zone_of(place: PlaceId) -> Zone {
    Zone(place.0 + 1)
}

/// Raumart und Wohnung eines Raums.
struct Room {
    kind: String,
    unit: String,
    /// Laufende Nummer der Wohnung im Viertel; sie wählt die Varianten.
    number: usize,
}

/// Ordnet jeder Fläche ihre Baufläche zu.
pub struct Skin<'a> {
    finish: &'a DistrictFinish,
    houses: Vec<&'a str>,
    hulls: BTreeMap<String, PlanRect>,
    rooms: BTreeMap<PlaceId, Room>,
}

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

/// Eintrag Nummer `n` einer Auswahl, reihum.
fn pick<T>(list: &[T], n: usize) -> Option<&T> {
    list.get(n.checked_rem(list.len())?)
}

impl<'a> Skin<'a> {
    pub fn new(
        finish: &'a DistrictFinish,
        def: &'a DistrictDef,
        layout: &DistrictLayout,
        gb: &Graybox,
    ) -> Self {
        let units = def.buildings.iter().flat_map(|b| &b.units).enumerate();
        let rooms = units.flat_map(|(number, unit)| {
            unit.rooms.iter().filter_map(move |room| {
                let known = Room {
                    kind: room.kind.clone(),
                    unit: unit.id.clone(),
                    number,
                };
                Some((layout.place_id(&room.id)?, known))
            })
        });
        Self {
            finish,
            houses: def.buildings.iter().map(|b| b.id.as_str()).collect(),
            hulls: hulls(gb),
            rooms: rooms.collect(),
        }
    }

    /// Wand eines Raums. Sobald sich Boden und Wand wieder zum selben Paar träfen, rückt die
    /// Wand eins weiter. So kommt jede Kombination einmal dran, bevor sich eine wiederholt.
    fn wall(&self, room: &Room) -> Option<&WallFinish> {
        let finish = self.finish.room(&room.kind)?;
        let (floors, walls) = (finish.floors.len().max(1), finish.walls.len().max(1));
        let round = (floors..).step_by(floors).find(|n| n % walls == 0)?;
        pick(&finish.walls, room.number + room.number / round)
    }

    /// Teilt eine Fläche in ihre Stücke. Laibungen gehören zu der Hausseite oder dem Raum,
    /// vor dem sie liegen.
    pub fn split(&self, look: Look, b: &GrayBox, face: LitFace) -> Vec<(Look, Piece, LitFace)> {
        let level = matches!(face.facing, Facing::Up | Facing::Down);
        let piece = match (look, face.place) {
            (Look::Street | Look::Sidewalk | Look::Courtyard, _) => {
                b.place.map_or(Piece::Whole, Piece::Place)
            }
            (Look::Wall | Look::Filler, Some(place)) => return self.split_wall(place, b, face),
            (Look::Wall | Look::Filler, None) if !level => {
                let hull = b.building.as_ref().and_then(|name| self.hulls.get(name));
                let side = hull.map_or(0, |hull| {
                    let mid = |k: usize| i32::midpoint(face.quad[0][k], face.quad[2][k]);
                    let (x, y) = (mid(0), mid(2));
                    let gaps = [x - hull.x0, hull.x1 - x, y - hull.y0, hull.y1 - y];
                    (0..4).min_by_key(|&i| gaps[i]).unwrap_or(0)
                });
                return vec![(Look::Facade, Piece::Side(side), face)];
            }
            (Look::Floor | Look::Ceiling | Look::Stairs, Some(place)) => Piece::Place(place),
            _ => Piece::Whole,
        };
        vec![(look, piece, face)]
    }

    /// Schneidet eine Wandfläche an der Oberkante des Sockels durch.
    fn split_wall(
        &self,
        place: PlaceId,
        b: &GrayBox,
        face: LitFace,
    ) -> Vec<(Look, Piece, LitFace)> {
        let wall = |face| (Look::Wall, Piece::Place(place), face);
        let dado = |face| (Look::Wall, Piece::Dado(place), face);
        let room = self.rooms.get(&place).and_then(|room| self.wall(room));
        let Some((_, _, height)) = room.and_then(|w| w.dado.as_ref()) else {
            return vec![wall(face)];
        };
        let cut = floor_elevation_mm(b.floor) + (height * 1000.0).round() as i32;
        let heights = face.quad.map(|corner| corner[1]);
        let (low, high) = heights
            .iter()
            .fold((i32::MAX, i32::MIN), |(l, h), &y| (l.min(y), h.max(y)));
        if low >= cut {
            return vec![wall(face)];
        }
        if high <= cut {
            return vec![dado(face)];
        }
        let (mut below, mut above) = (face.clone(), face);
        for corner in &mut below.quad {
            corner[1] = corner[1].min(cut);
        }
        for corner in &mut above.quad {
            corner[1] = corner[1].max(cut);
        }
        vec![dado(below), wall(above)]
    }

    /// Schichtmaterial eines Meshes; `None` bleibt einfarbig.
    pub fn layered(&self, building: Option<&str>, look: Look, piece: Piece) -> Option<Layered> {
        // Jedes Haus hat sein eigenes Zufallsmuster, über alle Stockwerke dasselbe.
        let house = self.houses.iter().position(|&b| Some(b) == building);
        let house = house.unwrap_or(0);
        let of = |(surface, condition): &Finish, seed, zone| {
            let mut out = Layered::new(Kind::Surface(surface.clone()), *condition, seed);
            out.zone = zone;
            Some(out)
        };
        let outside = |finish| of(finish, house as u16 + 1, OUTSIDE);
        let f = self.finish;
        match (look, piece) {
            (Look::Street, _) => return outside(&f.street),
            (Look::Sidewalk, _) => return outside(&f.sidewalk),
            (Look::Courtyard, _) => return outside(&f.courtyard),
            (Look::Roof, _) => return outside(&f.roof),
            (Look::Facade, _) => return outside(pick(&f.facades, house)?),
            (Look::Ground, _) => return of(&f.ground, 1, NO_SOURCES),
            _ => {}
        }
        let (Piece::Place(place) | Piece::Dado(place)) = piece else {
            return None;
        };
        let room = self.rooms.get(&place)?;
        let choice = f.room(&room.kind)?;
        let dado;
        let finish = match (look, piece) {
            (Look::Stairs, _) => &f.stairs,
            (Look::Floor, _) => pick(&choice.floors, room.number)?,
            (Look::Ceiling, _) => pick(&choice.ceilings, room.number)?,
            (Look::Wall, Piece::Dado(_)) => {
                let (surface, condition, _) = self.wall(room)?.dado.as_ref()?;
                dado = (surface.clone(), *condition);
                &dado
            }
            (Look::Wall, _) => &self.wall(room)?.wall,
            _ => return None,
        };
        let worn = f.units.get(&room.unit).copied().unwrap_or(1.0);
        let finish = (finish.0.clone(), finish.1 * worn);
        // Je Raum ein eigenes Muster; das Raster selbst läuft durch.
        of(&finish, place.0 as u16 + 20, zone_of(place))
    }
}

/// Quader in ganzen Millimetern als Quelle.
fn source(kind: &str, zone: Zone, plan: PlanRect, y0: i32, y1: i32) -> Source {
    Source {
        kind: kind.into(),
        min: Vec3::from([plan.x0, y0, plan.y0].map(mm_to_meters)),
        max: Vec3::from([plan.x1, y1, plan.y1].map(mm_to_meters)),
        zone,
    }
}

/// Streifen um eine Kante.
fn strip(edge: &Edge, half: i32) -> PlanRect {
    match edge.axis {
        WallAxis::AlongX => PlanRect::new(edge.from, edge.line - half, edge.to, edge.line + half),
        WallAxis::AlongZ => PlanRect::new(edge.line - half, edge.from, edge.line + half, edge.to),
    }
}

/// Alles in der Umgebung, das auf die Flächen wirkt. Einrichtung zählt, sobald ihr
/// Objekttyp in `known` steht, ebenso die Ecken unter der Decke als `corner_<Raumart>`.
pub fn sources(
    def: &DistrictDef,
    layout: &DistrictLayout,
    gb: &Graybox,
    spaces: &[Space],
    furnishing: &Furnishing,
    known: &BTreeMap<String, SourceDef>,
) -> Vec<Source> {
    let wall = WALL_THICKNESS_MM / 2;
    let mut out = Vec::new();
    let indoor = |place| spaces.iter().any(|s| s.place == place && !s.is_outdoor());
    for w in &gb.windows {
        let y = floor_elevation_mm(w.floor) + w.sill_mm;
        let plan = strip(&w.edge, wall);
        out.push(source("window_sill", OUTSIDE, plan, y - 20, y));
        for s in spaces.iter().filter(|s| !s.is_outdoor()) {
            if s.floor == w.floor && s.rect.intersect(&plan).is_some() {
                out.push(source("window_inside", zone_of(s.place), plan, y - 20, y));
            }
        }
    }
    for o in &gb.openings {
        let y = floor_elevation_mm(o.floor);
        let plan = strip(&o.edge, wall);
        if indoor(o.a) != indoor(o.b) {
            out.push(source("doorstep", OUTSIDE, plan, y - 50, y + 50));
        }
        for place in [o.a, o.b].into_iter().filter(|&p| indoor(p)) {
            out.push(source("doorway", zone_of(place), plan, y - 50, y));
        }
    }
    let units = def.buildings.iter().flat_map(|b| &b.units);
    for room in units.flat_map(|u| &u.rooms) {
        let kind = format!("corner_{}", room.kind);
        let Some(place) = layout.place_id(&room.id) else {
            continue;
        };
        if known.contains_key(&kind) {
            let r = PlanRect::from_grid(&room.rect);
            let y = floor_elevation_mm(room.floor) + CLEAR_HEIGHT_MM;
            for (x, z) in [(r.x0, r.y0), (r.x1, r.y0), (r.x0, r.y1), (r.x1, r.y1)] {
                let plan = PlanRect::new(x, z, x, z);
                out.push(source(&kind, zone_of(place), plan, y - 100, y));
            }
        }
    }
    let hulls = hulls(gb);
    for hull in hulls.values() {
        out.push(source("wall_base", OUTSIDE, *hull, -50, 0));
        out.push(source("roof_drip", OUTSIDE, hull.grow(50), -50, 0));
    }
    for roof in gb.boxes.iter().filter(|b| b.kind == BoxKind::Roof) {
        let Some(hull) = roof.building.as_ref().and_then(|name| hulls.get(name)) else {
            continue;
        };
        let y = roof.min_mm[1];
        out.push(source("roof_edge", OUTSIDE, *hull, y - 20, y));
        for (x, z) in [
            (hull.x0, hull.y0),
            (hull.x1, hull.y0),
            (hull.x0, hull.y1),
            (hull.x1, hull.y1),
        ] {
            out.push(source(
                "wall_corner",
                OUTSIDE,
                PlanRect::new(x, z, x, z),
                0,
                y,
            ));
        }
    }
    let zones = |kind: OutdoorZoneKind| {
        let of_kind = def.outdoor.iter().filter(move |z| z.kind == kind);
        of_kind.map(|z| PlanRect::from_grid(&z.rect))
    };
    for walk in zones(OutdoorZoneKind::Sidewalk) {
        for street in zones(OutdoorZoneKind::Street) {
            for edge in city_graybox::walls::shared_edges(&walk, &street) {
                out.push(source("gutter", OUTSIDE, strip(&edge, 60), -50, 0));
            }
        }
    }
    for p in &furnishing.placements {
        if let Some(plan) = p.footprint.filter(|_| known.contains_key(&p.object_type)) {
            let y = floor_elevation_mm(p.floor);
            let zone = if indoor(p.place) {
                zone_of(p.place)
            } else {
                OUTSIDE
            };
            out.push(source(&p.object_type, zone, plan, y, y + p.height_mm));
        }
    }
    // Die Hoftonnen sind Kulisse und machen trotzdem Schmutz, gleich welcher Farbe. Was
    // nebeneinandersteht, ist eine Quelle: Je Mesh wirken nur `MAX_SOURCES`.
    const BIN: &str = "trash_bin";
    const SIDE_BY_SIDE_MM: i32 = 300;
    let mut groups: Vec<(PlanRect, [i32; 2])> = Vec::new();
    for d in &furnishing.decor {
        if !d.prop.starts_with(BIN) || !known.contains_key(BIN) || indoor(d.place) {
            continue;
        }
        let near = d.way.grow(SIDE_BY_SIDE_MM);
        match groups.iter_mut().find(|(plan, _)| plan.overlaps(&near)) {
            Some((plan, _)) => *plan = plan.union_bounds(&d.way),
            None => groups.push((d.way, [d.min_mm[1], d.max_mm[1]])),
        }
    }
    for (plan, [low, high]) in groups {
        out.push(source(BIN, OUTSIDE, plan, low, high));
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use city_content::Registry;
    use city_content::materials::MaterialsDef;

    use super::*;

    fn materials() -> MaterialsDef {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        MaterialsDef::load(root.join("assets/materials/materials.ron")).unwrap()
    }

    /// Alle Stücke der Wände, Böden und Decken mit ihren Flächen.
    fn pieces(reg: &Registry, skin: &Skin) -> Vec<(Look, Piece, LitFace)> {
        let (def, layout) = (reg.district("mini"), reg.district_layout("mini"));
        let spaces = city_graybox::spaces(def.unwrap(), layout.unwrap()).0;
        let (gb, _) = city_graybox::furnish_registry(reg, "mini").unwrap();
        let mut out = Vec::new();
        for b in &gb.boxes {
            let look = match b.kind {
                BoxKind::Wall => Look::Wall,
                BoxKind::Floor => Look::Floor,
                BoxKind::Ceiling => Look::Ceiling,
                _ => continue,
            };
            for face in city_graybox::lit_faces(b, &spaces) {
                out.extend(skin.split(look, b, face));
            }
        }
        out
    }

    fn with_skin<T>(f: impl FnOnce(&Registry, &Skin) -> T) -> T {
        let reg = crate::walk_tests::registry();
        let (gb, _) = city_graybox::furnish_registry(&reg, "mini").unwrap();
        let materials = materials();
        let (def, layout) = (reg.district("mini"), reg.district_layout("mini"));
        let skin = Skin::new(&materials.district, def.unwrap(), layout.unwrap(), &gb);
        f(&reg, &skin)
    }

    #[test]
    fn everything_in_a_room_has_layers() {
        with_skin(|reg, skin| {
            let mut rooms = BTreeSet::new();
            for (look, piece, face) in pieces(reg, skin) {
                if face.place.is_some() {
                    let layered = skin.layered(Some("house_a"), look, piece);
                    let layered = layered.unwrap_or_else(|| panic!("{look:?} {piece:?}"));
                    assert_ne!(layered.zone, OUTSIDE);
                    rooms.insert(face.place);
                }
            }
            assert_eq!(rooms.len(), skin.rooms.len());
            for look in [Look::Street, Look::Courtyard, Look::Ground, Look::Roof] {
                assert!(skin.layered(None, look, Piece::Whole).is_some());
            }
            assert!(skin.layered(None, Look::Glass, Piece::Whole).is_none());
        });
    }

    #[test]
    fn outer_walls_split_into_four_sides() {
        with_skin(|reg, skin| {
            for (look, piece, face) in pieces(reg, skin) {
                let level = matches!(face.facing, Facing::Up | Facing::Down);
                let outer = matches!(piece, Piece::Side(_));
                assert_eq!(look == Look::Facade, outer);
                if look == Look::Wall {
                    assert!(face.place.is_some() || level);
                }
            }
        });
    }

    /// Der Schnitt am Sockel lässt keine Lücke und keine Überlappung.
    #[test]
    fn dado_cut_keeps_the_whole_wall() {
        with_skin(|reg, skin| {
            let (gb, _) = city_graybox::furnish_registry(reg, "mini").unwrap();
            let (def, layout) = (reg.district("mini"), reg.district_layout("mini"));
            let spaces = city_graybox::spaces(def.unwrap(), layout.unwrap()).0;
            let height = |f: &LitFace| {
                let y = f.quad.map(|c| c[1]);
                y.iter().max().unwrap() - y.iter().min().unwrap()
            };
            let mut cuts = 0;
            for b in gb.boxes.iter().filter(|b| b.kind == BoxKind::Wall) {
                for face in city_graybox::lit_faces(b, &spaces) {
                    let parts = skin.split(Look::Wall, b, face.clone());
                    let sum: i32 = parts.iter().map(|(_, _, f)| height(f)).sum();
                    assert_eq!(sum, height(&face));
                    cuts += usize::from(parts.len() == 2);
                }
            }
            assert!(cuts > 0);
        });
    }

    /// Wohnzimmer unterscheiden sich, und die Bruchbude ist die schlechteste.
    #[test]
    fn flats_differ() {
        with_skin(|reg, skin| {
            let layout = reg.district_layout("mini").unwrap();
            let get = |unit: &str, look| {
                let place = ["living", "room"]
                    .iter()
                    .find_map(|room| layout.place_id(&format!("{unit}_{room}")))
                    .unwrap();
                skin.layered(None, look, Piece::Place(place)).unwrap()
            };
            let flats = ["a_flat_1", "a_flat_2", "a_flat_3", "a_flat_4", "a_flat_5"];
            for look in [Look::Floor, Look::Wall] {
                let kinds: BTreeSet<_> = flats
                    .iter()
                    .map(|f| format!("{:?}", get(f, look).kind))
                    .collect();
                assert!(kinds.len() >= 3, "{look:?}: {kinds:?}");
            }
            let pairs: BTreeSet<_> = ["a_flat_1", "a_flat_5", "b_flat_1", "b_flat_5"]
                .map(|f| (get(f, Look::Floor).kind, get(f, Look::Wall).kind))
                .map(|pair| format!("{pair:?}"))
                .into();
            assert_eq!(pairs.len(), 4, "{pairs:?}");
            let worst = get("a_flat_2", Look::Wall).condition;
            assert!(worst < get("a_flat_1", Look::Wall).condition);
        });
    }

    /// Jede Quelle steht in der Datei, und was drinnen steht, wirkt nur dort.
    #[test]
    fn sources_come_from_the_plan() {
        let reg = crate::walk_tests::registry();
        let def = reg.district("mini").unwrap();
        let layout = reg.district_layout("mini").unwrap();
        let (gb, furnishing) = city_graybox::furnish_registry(&reg, "mini").unwrap();
        let spaces = city_graybox::spaces(def, layout).0;
        let known = materials().sources;
        let sources = sources(def, layout, &gb, &spaces, &furnishing, &known);
        assert!(sources.iter().all(|s| s.min.cmple(s.max).all()));
        for s in &sources {
            assert!(known.contains_key(&s.kind), "{}", s.kind);
        }
        let count = |kind: &str| sources.iter().filter(|s| s.kind == kind).count();
        assert_eq!(count("window_sill"), gb.windows.len());
        assert_eq!(count("window_inside"), gb.windows.len());
        for kind in [
            "doorstep",
            "gutter",
            "wall_base",
            "roof_edge",
            "wall_corner",
        ] {
            assert!(count(kind) > 0, "{kind}");
        }
        for (kind, inside) in [
            ("street_trash_can", false),
            ("stove", true),
            ("shower", true),
        ] {
            assert!(count(kind) > 0, "{kind}");
            let of_kind = sources.iter().filter(|s| s.kind == kind);
            assert!(of_kind.clone().all(|s| (s.zone != OUTSIDE) == inside));
        }
        // Auch die Tonnen der beiden Höfe, die nur Kulisse sind, je Müllplatz eine Quelle.
        let objects = furnishing.placements.iter();
        let objects = objects.filter(|p| p.object_type == "trash_bin").count();
        assert_eq!(count("trash_bin"), objects + 2);
    }
}
