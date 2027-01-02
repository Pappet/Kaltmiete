//! Lichtschalter (Issue #247, Notiz 0068): je Raum mit Schalter einer, innen neben der Tür.
//!
//! Hat ein Raum mehrere Türen, sitzt er an der, durch die man von draußen kommt. Er sitzt
//! auf der Seite der Klinke: Dorthin schwingt das Blatt nicht. Ist dort kein Platz, sitzt er
//! auf der Seite des Bands. Frei heißt: weder Öffnung noch Fenster in der Wand, kein Möbel
//! davor und nicht in der Zimmerecke.

use crate::boxes::PlanRect;
use crate::coords::floor_elevation_mm;
use crate::lit::Facing;
use crate::walls::{Opening, WALL_THICKNESS_MM, WallAxis};
use crate::{Furnishing, Graybox};
use city_content::{DistrictLayout, LampControl, PlaceMeta, UnitKind};
use city_core::PlaceId;

/// Kantenlänge des Schalters und wie weit er aus der Wand steht.
pub const SWITCH_SIZE_MM: i32 = 80;
pub const SWITCH_DEPTH_MM: i32 = 12;
/// Höhe seiner Mitte über dem Boden.
pub const SWITCH_HEIGHT_MM: i32 = 1_100;
/// Abstände seiner Mitte von der Türöffnung, der nächste freie zählt.
const BESIDE_MM: [i32; 3] = [150, 250, 400];
/// So viel Platz bleibt vor ihm.
const FRONT_MM: i32 = 900;
/// So viel Platz bleibt neben ihm, zu Zargen, Fenstern, Möbeln und Ecken.
const MARGIN_MM: i32 = 60;

/// Ein Lichtschalter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LightSwitch {
    /// Raum, in dem er sitzt und dessen Licht er schaltet.
    pub place: PlaceId,
    pub key: String,
    pub building: Option<String>,
    pub floor: i8,
    /// Portal der Tür, neben der er sitzt.
    pub portal: usize,
    /// Zeigt von der Wand in den Raum.
    pub facing: Facing,
    pub min_mm: [i32; 3],
    pub max_mm: [i32; 3],
}

impl LightSwitch {
    /// Was vor und um ihn frei bleibt: Fläche im Grundriss, Unter- und Oberkante (mm, Welt).
    pub(crate) fn keep_free(&self) -> (PlanRect, i32, i32) {
        let plan = PlanRect::new(
            self.min_mm[0],
            self.min_mm[2],
            self.max_mm[0],
            self.max_mm[2],
        );
        let [x, _, z] = self.facing.normal().map(|n| n * FRONT_MM);
        let front = PlanRect::new(plan.x0 + x, plan.y0 + z, plan.x1 + x, plan.y1 + z);
        let area = front.union_bounds(&plan).grow(MARGIN_MM);
        let [low, high] = [self.min_mm[1] - MARGIN_MM, self.max_mm[1] + MARGIN_MM];
        (area, low, high)
    }
}

/// Je kleiner, desto weiter draußen liegt der Ort hinter einer Tür von `room`.
fn depth(room: &PlaceMeta, other: &PlaceMeta) -> u8 {
    match other.unit_kind {
        _ if other.unit_id == room.unit_id => 4,
        None => 0,
        Some(UnitKind::Common) => 1,
        Some(UnitKind::Shop | UnitKind::Staff) => 2,
        Some(UnitKind::Apartment) => 3,
    }
}

/// Schalter aller Räume, die einen haben ([`PlaceMeta::lamp`]), nach `PlaceId`. Ein Raum
/// ohne freie Stelle fehlt; in `mini` gibt es keinen.
pub fn light_switches(
    layout: &DistrictLayout,
    gb: &Graybox,
    furn: &Furnishing,
) -> Vec<LightSwitch> {
    let mut out = Vec::new();
    for &place in layout.place_ids().values() {
        let Some(room) = layout.place_meta(place) else {
            continue;
        };
        if room.lamp() != Some(LampControl::Switch) {
            continue;
        }
        let mut doors: Vec<&Opening> = gb.openings.iter().collect();
        doors.retain(|o| o.a == place || o.b == place);
        doors.sort_by_key(|o| {
            let other = layout.place_meta(if o.a == place { o.b } else { o.a });
            (other.map_or(u8::MAX, |m| depth(room, m)), o.portal)
        });
        let spots = doors.iter().flat_map(|o| spots(room, o));
        out.extend(spots.into_iter().find(|s| is_free(s, room, gb, furn)));
    }
    out.sort_by_key(|s| s.place);
    out
}

/// Mögliche Stellen neben einer Tür, die beste zuerst.
fn spots(room: &PlaceMeta, o: &Opening) -> Vec<LightSwitch> {
    // `a_first`: `a` liegt auf der Seite mit der kleineren Koordinate.
    let inward = if (o.a == room.id) == o.a_first { -1 } else { 1 };
    let facing = match (o.edge.axis, inward) {
        (WallAxis::AlongX, 1) => Facing::South,
        (WallAxis::AlongX, _) => Facing::North,
        (WallAxis::AlongZ, 1) => Facing::East,
        (WallAxis::AlongZ, _) => Facing::West,
    };
    let wall = o.edge.line + inward * WALL_THICKNESS_MM / 2;
    let front = wall + inward * SWITCH_DEPTH_MM;
    let half = SWITCH_SIZE_MM / 2;
    let middle = floor_elevation_mm(o.floor) + SWITCH_HEIGHT_MM;
    // Das Band sitzt am Anfang der Kante, die Klinke am Ende (`city_view::doors`).
    let latch = BESIDE_MM.map(|d| o.edge.to + d);
    let hinge = BESIDE_MM.map(|d| o.edge.from - d);
    let at = |along: i32| {
        let across = [wall.min(front), wall.max(front)];
        let [x, z] = match o.edge.axis {
            WallAxis::AlongX => [[along - half, along + half], across],
            WallAxis::AlongZ => [across, [along - half, along + half]],
        };
        LightSwitch {
            place: room.id,
            key: room.key.clone(),
            building: room.building_id.clone(),
            floor: o.floor,
            portal: o.portal,
            facing,
            min_mm: [x[0], middle - half, z[0]],
            max_mm: [x[1], middle + half, z[1]],
        }
    };
    latch.into_iter().chain(hinge).map(at).collect()
}

fn is_free(s: &LightSwitch, room: &PlaceMeta, gb: &Graybox, furn: &Furnishing) -> bool {
    let plan = PlanRect::new(s.min_mm[0], s.min_mm[2], s.max_mm[0], s.max_mm[2]);
    let around = plan.grow(MARGIN_MM);
    let (front, low, _) = s.keep_free();
    let floor = |f: i8| f == s.floor;
    // Innenseite der Wände: Der Schalter liegt daran, zu den Seiten bleibt Platz.
    let inner = room.rect.is_some_and(|r| {
        let r = PlanRect::from_grid(&r).grow(-WALL_THICKNESS_MM / 2);
        let near = match s.facing {
            Facing::North | Facing::South => PlanRect::new(around.x0, plan.y0, around.x1, plan.y1),
            _ => PlanRect::new(plan.x0, around.y0, plan.x1, around.y1),
        };
        r.intersect(&near) == Some(near)
    });
    let half = WALL_THICKNESS_MM / 2;
    let holes = gb
        .openings
        .iter()
        .filter(|o| floor(o.floor))
        .map(|o| o.edge);
    let panes = gb.windows.iter().filter(|w| floor(w.floor)).map(|w| w.edge);
    let mut holes = holes.chain(panes).map(|e| e.band(half));
    let mut boxes = furn.boxes.iter();
    inner
        && !holes.any(|h| h.overlaps(&around))
        && !boxes.any(|b| {
            let r = PlanRect::new(b.min_mm[0], b.min_mm[2], b.max_mm[0], b.max_mm[2]);
            // Was niedriger ist, stört nicht.
            floor(b.floor) && b.max_mm[1] > low && r.overlaps(&front)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use city_content::Registry;

    /// Jeder Raum von `mini`, dessen Licht man schaltet, hat genau einen Schalter, an der
    /// Tür nach draußen. Er liegt auf der Wand, und sein Raum ist der davor.
    #[test]
    fn jeder_raum_hat_einen_schalter() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content");
        let registry = Registry::load_dir(dir).unwrap();
        let layout = registry.district_layout("mini").unwrap();
        let (gb, furn) = crate::furnish_registry(&registry, "mini").unwrap();
        let all = light_switches(layout, &gb, &furn);
        let metas = layout.place_ids().values();
        let wanted: Vec<PlaceId> = metas
            .copied()
            .filter(|&p| layout.place_meta(p).unwrap().lamp() == Some(LampControl::Switch))
            .collect();
        assert_eq!(all.iter().map(|s| s.place).collect::<Vec<_>>(), {
            let mut wanted = wanted.clone();
            wanted.sort();
            wanted
        });
        // Ohne Schalter: neun Treppenhäuser, der Keller, fünf Läden und das WC der Kneipe.
        assert_eq!((wanted.len(), 68 - wanted.len()), (52, 16));
        for s in &all {
            let door = gb.openings.iter().find(|o| o.portal == s.portal).unwrap();
            let other = if door.a == s.place {
                &door.b_key
            } else {
                &door.a_key
            };
            println!("{} neben der Tür zu {other}: {:?}", s.key, s.min_mm);
            if s.key.ends_with("_living") || s.key == "a_flat_2_room" {
                assert!(other.contains("_stairs_"), "{} zu {other}", s.key);
            }
            let mid = [0, 2].map(|i| (s.min_mm[i] + s.max_mm[i]) / 2);
            let rect = PlanRect::from_grid(&layout.place_meta(s.place).unwrap().rect.unwrap());
            let point = PlanRect::new(mid[0], mid[1], mid[0] + 1, mid[1] + 1);
            assert!(rect.overlaps(&point), "{}", s.key);
            // Dahinter ist Wand.
            let n = s.facing.normal();
            let behind = [mid[0] - 50 * n[0], s.min_mm[1] + 40, mid[1] - 50 * n[2]];
            assert!(gb.boxes.iter().any(|b| b.contains_mm(behind)), "{}", s.key);
        }
    }
}
