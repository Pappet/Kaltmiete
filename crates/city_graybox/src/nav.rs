//! Begehbare Flächen je Ort als Nav-Eingabe (Aufgabe 3.2, Notiz 0036).
//!
//! `city_graybox` hat im MVP die Import-Rolle: [`nav_input`] liefert je Ort
//! mit Rechteck eine Kachel ([`NavTile`], `TileId = PlaceId`) als
//! Dreiecksliste für `city_nav::NavBackend::build` und je Portal die
//! Übergabepunkte ([`NavPortal`]).
//!
//! **Fläche je Ort `P`** (Stockwerk `f`, Höhe `e`):
//!
//! - Grundflächen: das Rechteck von `P` und die **Schwellen** in den
//!   Nachbarorten. Eine Schwelle ist das Band ±(Wandstärke/2 +
//!   [`NAV_APRON_MM`]) um die Öffnung bzw. ±[`NAV_APRON_MM`] um die 1,0 m
//!   breite Gehweg-Kante, geschnitten mit dem Rechteck des **Nachbarn** (der
//!   eigene Teil ist schon Boden). Ohne diese Vorzone fräße die Erosion von
//!   der Kachelkante her die Türmitte in beiden Kacheln weg.
//! - Davon abgezogen: Wände und Füller des Stockwerks (ohne Stürze), alle
//!   Möbel-Grundflächen des Stockwerks ([`blocks_nav`]) und die
//!   Treppen-Fußabdrücke (der eigene Aufgang und das Loch einer Treppe von
//!   unten). Die Stücke aus [`PlanRect::subtract`] sind disjunkt und werden
//!   im Backend geschlossen gerastert.
//! - Im unteren Ort einer Treppe: beide Rampen (dieselben wie
//!   [`crate::colliders::stair_ramps`]) und die Oberseite des Podests. Die
//!   untere Kachel ist so ein Höhenfeld mit einer Fläche je Zelle.
//!
//! **Übergang oben an der Treppe** (gestapelte Treppen haben keinen
//! gemeinsamen begehbaren Punkt gleicher Höhe in beiden Kacheln): ein
//! **festes Stück** aus Lauf 2 oben ([`NAV_STAIR_FLIGHT_MM`] vor der
//! Lochkante, untere Kachel) → Lochkante (`tile: None`) → Austritt (obere
//! Kachel). Es liegt wie das Endstück Zugangspunkt → Slot außerhalb von
//! `find_path`; 3.4 prüft beide getrennt.
//!
//! Ganze mm, feste Reihenfolgen, keine Maps über Hashes.

use crate::boxes::{BoxKind, PlanRect};
use crate::colliders::stair_ramps;
use crate::coords::{FLOOR_HEIGHT_MM, floor_elevation_mm, meters_to_mm, mm_to_meters};
use crate::furniture::FurnitureBox;
use crate::placement::{Furnishing, PORTAL_ACCESS_MM};
use crate::stairs::{
    FLIGHT_WIDTH_MM, RISERS_PER_FLIGHT, STAIR_WIDTH_MM, Stair, TREAD_MM, TREADS_PER_FLIGHT,
    riser_height_mm,
};
use crate::walls::{Edge, WALL_THICKNESS_MM, WallAxis, sidewalk_edge};
use crate::{Graybox, Space, spaces};
use city_content::{DistrictDef, DistrictLayout, PortalKind};
use city_core::PlaceId;
use city_nav::{EdgeKind, NavBuildInput, TileId, Vec3};
use std::collections::BTreeMap;

/// Vorzone der Schwellen in die Nachbarkachel, ab Wandfläche bzw.
/// Zonengrenze. Bindend ist der Gehweg-Übergang (ohne Wand):
/// `NAV_APRON_MM − C/2 ≥ R`, auf Zellgrenzen also mindestens
/// `agent_radius + cell_size` = 0,4 m; 0,5 m lassen eine Zelle Reserve und
/// bleiben mit der halben Wand (0,6 m) in der Türvorzone (0,9 m).
pub const NAV_APRON_MM: i32 = 500;

/// Übergabepunkt auf Lauf 2 im unteren Ort, Abstand vom oberen Laufende
/// (Lochkante). Begehbar ab 0,4 m (Plan §9.5), Reserve 0,2 m.
pub const NAV_STAIR_FLIGHT_MM: i32 = 600;

/// Punkt eines Portals in einer Kachel (`tile: None`: Lochkante oben an der
/// Treppe, in keiner Kachel begehbar).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NavPoint {
    pub tile: Option<TileId>,
    /// Weltpunkt `[X, Y, Z]` in mm.
    pub point_mm: [i32; 3],
}

impl NavPoint {
    /// Punkt in Metern.
    pub fn point(&self) -> Vec3 {
        crate::coords::mm_to_world(self.point_mm)
    }
}

/// Übergabepunkte eines Portals.
///
/// | Art | Punkte |
/// | --- | --- |
/// | Tür, Durchgang | `[(a, Türmitte), (b, Türmitte)]` |
/// | Gehweg | `[(a, Position), (b, Position)]` auf Höhe 0 |
/// | Treppe | `[(unten, Antritt), (unten, Lauf 2 oben), (None, Lochkante), (oben, Austritt)]` |
/// | Tram | keine |
///
/// **Feste Stücke außerhalb von `find_path`:** Lauf 2 oben → Lochkante →
/// Austritt (und rückwärts) sowie das Endstück Zugangspunkt → Slot. Sie
/// liegen nicht auf begehbaren Zellen; 3.4 prüft sie getrennt (gegen
/// `stair_ramps` bzw. die Slot-Pose).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavPortal {
    /// Index in `DistrictDef::portals`.
    pub portal: usize,
    pub kind: EdgeKind,
    pub a: PlaceId,
    pub b: PlaceId,
    pub points: Vec<NavPoint>,
}

/// Kachel eines Orts.
#[derive(Clone, Debug)]
pub struct NavTile {
    pub tile: TileId,
    pub place: PlaceId,
    /// Schlüssel des Orts (Tests, Logs).
    pub key: String,
    pub input: NavBuildInput,
}

/// Nav-Eingabe eines Viertels.
#[derive(Clone, Debug, Default)]
pub struct NavInput {
    /// Je Ort mit Rechteck eine Kachel, sortiert nach `PlaceId`.
    pub tiles: Vec<NavTile>,
    /// Portale in Definitionsreihenfolge (beide Orte bekannt).
    pub portals: Vec<NavPortal>,
}

impl NavInput {
    /// Kachel eines Orts.
    pub fn tile(&self, place: PlaceId) -> Option<&NavTile> {
        self.tiles
            .binary_search_by_key(&place, |t| t.place)
            .ok()
            .map(|i| &self.tiles[i])
    }
}

/// **[P1, vorläufig]** Ist eine Möbel-Grundfläche für die Navigation ein
/// Hindernis? Empfohlene Variante (a): jede, auch das Haltestellendach,
/// gleich den Kollidern aus 3.1b. Bis Peter bestätigt; für Variante (b)
/// gäbe diese Funktion für `object_type == "tram_stop"` `false` zurück (dann
/// gilt die Invariante „Regel 5 begehbar ⇒ Nav begehbar“ für diesen Typ nur
/// noch in eine Richtung).
pub fn blocks_nav(furniture: &FurnitureBox) -> bool {
    let _ = furniture;
    true
}

/// Boden-Stücke: `ground` ohne `cuts`, sortiert und ohne Doppelte
/// abgezogen ([`PlanRect::subtract`], deterministisch und disjunkt).
pub(crate) fn floor_pieces(ground: &PlanRect, cuts: &[PlanRect]) -> Vec<PlanRect> {
    let mut cuts: Vec<PlanRect> = cuts
        .iter()
        .filter(|c| c.overlaps(ground))
        .copied()
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    ground.subtract(&cuts)
}

/// Rechteck im Grundriss (mm) auf Höhe `y` als zwei Dreiecke mit `n_y > 0`:
/// `(x0,z0) (x0,z1) (x1,z0)` und `(x1,z0) (x0,z1) (x1,z1)`, je 4 eigene Ecken.
pub(crate) fn push_rect(input: &mut NavBuildInput, rect: &PlanRect, y_mm: i32) {
    push_quad(input, rect, [y_mm; 4]);
}

/// Rechteck mit Eckhöhen `(x0,z0) (x0,z1) (x1,z0) (x1,z1)` (mm).
fn push_quad(input: &mut NavBuildInput, r: &PlanRect, h: [i32; 4]) {
    let base = input.vertices.len() as u32;
    for (x, z, y) in [
        (r.x0, r.y0, h[0]),
        (r.x0, r.y1, h[1]),
        (r.x1, r.y0, h[2]),
        (r.x1, r.y1, h[3]),
    ] {
        input
            .vertices
            .push(Vec3::new(mm_to_meters(x), mm_to_meters(y), mm_to_meters(z)));
    }
    input.triangles.push([base, base + 1, base + 2]);
    input.triangles.push([base + 2, base + 1, base + 3]);
}

/// Rampe von `from` nach `to` (Oberkante, Mitte der Laufbreite, Welt-mm),
/// eine Laufbreite quer zur Achse.
fn push_ramp(input: &mut NavBuildInput, from: [i32; 3], to: [i32; 3], axis: WallAxis) {
    let half = FLIGHT_WIDTH_MM / 2;
    match axis {
        WallAxis::AlongZ => {
            let v = from[0];
            let (z0, z1) = (from[2].min(to[2]), from[2].max(to[2]));
            let h = |z: i32| if z == from[2] { from[1] } else { to[1] };
            let r = PlanRect::new(v - half, z0, v + half, z1);
            push_quad(input, &r, [h(z0), h(z1), h(z0), h(z1)]);
        }
        WallAxis::AlongX => {
            let v = from[2];
            let (x0, x1) = (from[0].min(to[0]), from[0].max(to[0]));
            let h = |x: i32| if x == from[0] { from[1] } else { to[1] };
            let r = PlanRect::new(x0, v - half, x1, v + half);
            push_quad(input, &r, [h(x0), h(x0), h(x1), h(x1)]);
        }
    }
}

/// Weltpunkt einer Treppe aus Achsposition `u`, Querposition `v` und Höhe `h`.
fn stair_point(st: &Stair, u: i32, v: i32, h: i32) -> [i32; 3] {
    match st.axis {
        WallAxis::AlongX => [u, h, v],
        WallAxis::AlongZ => [v, h, u],
    }
}

/// Die vier Treppenpunkte: Antritt, Lauf 2 oben, Lochkante, Austritt.
pub(crate) fn stair_points(st: &Stair) -> [[i32; 3]; 4] {
    let f = st.footprint;
    let (u, v_wall) = match st.axis {
        WallAxis::AlongX => (f.x0, f.y1),
        WallAxis::AlongZ => (f.y0, f.x1),
    };
    let e = floor_elevation_mm(st.floor);
    let wall_lane = v_wall - FLIGHT_WIDTH_MM / 2;
    let inner_lane = v_wall - STAIR_WIDTH_MM + FLIGHT_WIDTH_MM / 2;
    // Lauf 2: von u + Lauf + Auftritt (Podest) bis u (oberer Boden).
    let landing = riser_height_mm(RISERS_PER_FLIGHT);
    let top = riser_height_mm(2 * RISERS_PER_FLIGHT);
    let len = i64::from(TREADS_PER_FLIGHT * TREAD_MM + TREAD_MM);
    let drop = i64::from(top - landing) * i64::from(NAV_STAIR_FLIGHT_MM);
    // Gerundet halb von null weg (positiv).
    let below_top = ((2 * drop + len) / (2 * len)) as i32;
    [
        stair_point(st, u - PORTAL_ACCESS_MM, wall_lane, e),
        stair_point(st, u + NAV_STAIR_FLIGHT_MM, inner_lane, e + top - below_top),
        stair_point(st, u, inner_lane, e + top),
        stair_point(st, u - PORTAL_ACCESS_MM, inner_lane, e + FLOOR_HEIGHT_MM),
    ]
}

/// Nav-Eingabe eines Viertels (siehe Moduldoku). Ohne Möbel:
/// `nav_input(def, layout, &gb, &Furnishing::default())`.
pub fn nav_input(
    def: &DistrictDef,
    layout: &DistrictLayout,
    gb: &Graybox,
    furn: &Furnishing,
) -> NavInput {
    let (all, _) = spaces(def, layout);
    let by_place: BTreeMap<PlaceId, &Space> = all.iter().map(|s| (s.place, s)).collect();
    let by_key: BTreeMap<&str, &Space> = all.iter().map(|s| (s.key.as_str(), s)).collect();

    // Schwellen je Ort, in Portalreihenfolge: (Portal, Fläche im Nachbarort).
    let mut thresholds: BTreeMap<PlaceId, Vec<(usize, PlanRect)>> = BTreeMap::new();
    let mut add = |place: PlaceId, portal: usize, band: PlanRect, other: &Space| {
        if let Some(r) = band.intersect(&other.rect) {
            thresholds.entry(place).or_default().push((portal, r));
        }
    };
    for o in &gb.openings {
        let band = o.edge.band(WALL_THICKNESS_MM / 2 + NAV_APRON_MM);
        if let (Some(a), Some(b)) = (by_place.get(&o.a), by_place.get(&o.b)) {
            add(o.a, o.portal, band, b);
            add(o.b, o.portal, band, a);
        }
    }
    let mut sidewalk_edges: BTreeMap<usize, Edge> = BTreeMap::new();
    for (index, p) in def.portals.iter().enumerate() {
        if p.kind != PortalKind::Sidewalk {
            continue;
        }
        let (Some(a), Some(b), Some(pos)) = (
            by_key.get(p.a.as_str()),
            by_key.get(p.b.as_str()),
            p.position,
        ) else {
            continue;
        };
        let pos = (
            meters_to_mm(f64::from(pos.0)),
            meters_to_mm(f64::from(pos.1)),
        );
        let Some(edge) = sidewalk_edge(&a.rect, &b.rect, pos) else {
            continue;
        };
        sidewalk_edges.insert(index, edge);
        let band = edge.band(NAV_APRON_MM);
        add(a.place, index, band, b);
        add(b.place, index, band, a);
    }
    for list in thresholds.values_mut() {
        list.sort_by_key(|&(portal, r)| (portal, r));
    }

    let mut tiles = Vec::new();
    let mut sorted: Vec<&Space> = all.iter().collect();
    sorted.sort_by_key(|s| s.place);
    for s in sorted {
        let e = floor_elevation_mm(s.floor);
        let mut cuts: Vec<PlanRect> = gb
            .boxes
            .iter()
            .filter(|b| {
                matches!(b.kind, BoxKind::Wall | BoxKind::Filler)
                    && b.floor == s.floor
                    && b.min_mm[1] <= e
            })
            .map(|b| b.plan())
            .collect();
        cuts.extend(
            furn.boxes
                .iter()
                .filter(|f| f.floor == s.floor && blocks_nav(f))
                .map(|f| PlanRect::new(f.min_mm[0], f.min_mm[2], f.max_mm[0], f.max_mm[2])),
        );
        cuts.extend(
            gb.stairs
                .iter()
                .filter(|st| st.floor == s.floor || st.floor == s.floor - 1)
                .map(|st| st.footprint),
        );
        let mut input = NavBuildInput::default();
        let grounds = std::iter::once(s.rect).chain(
            thresholds
                .get(&s.place)
                .into_iter()
                .flatten()
                .map(|&(_, r)| r),
        );
        for ground in grounds {
            for piece in floor_pieces(&ground, &cuts) {
                push_rect(&mut input, &piece, e);
            }
        }
        for st in gb.stairs.iter().filter(|st| st.lower == s.place) {
            for (from, to) in stair_ramps(st) {
                push_ramp(&mut input, from, to, st.axis);
            }
            for b in st.boxes().iter().filter(|b| b.kind == BoxKind::Landing) {
                push_rect(&mut input, &b.plan(), b.max_mm[1]);
            }
        }
        tiles.push(NavTile {
            tile: TileId(s.place.raw()),
            place: s.place,
            key: s.key.clone(),
            input,
        });
    }

    let mut portals = Vec::new();
    for (index, p) in def.portals.iter().enumerate() {
        let (Some(a), Some(b)) = (layout.place_id(&p.a), layout.place_id(&p.b)) else {
            continue;
        };
        let tile = |place: PlaceId| by_place.contains_key(&place).then_some(TileId(place.raw()));
        let mut points = Vec::new();
        match p.kind {
            PortalKind::Door { .. } | PortalKind::Passage => {
                if let Some(o) = gb.openings.iter().find(|o| o.portal == index) {
                    let mid = (o.edge.from + o.edge.to) / 2;
                    let y = floor_elevation_mm(o.floor);
                    let at = match o.edge.axis {
                        WallAxis::AlongX => [mid, y, o.edge.line],
                        WallAxis::AlongZ => [o.edge.line, y, mid],
                    };
                    for place in [a, b] {
                        points.push(NavPoint {
                            tile: tile(place),
                            point_mm: at,
                        });
                    }
                }
            }
            PortalKind::Sidewalk => {
                if let (true, Some((x, y))) = (sidewalk_edges.contains_key(&index), p.position) {
                    let at = [meters_to_mm(f64::from(x)), 0, meters_to_mm(f64::from(y))];
                    for place in [a, b] {
                        points.push(NavPoint {
                            tile: tile(place),
                            point_mm: at,
                        });
                    }
                }
            }
            PortalKind::Stairs => {
                if let Some(st) = gb.stairs.iter().find(|st| st.portal == index) {
                    let [start, flight, hole, exit] = stair_points(st);
                    let (lo, up) = (tile(st.lower), tile(st.upper));
                    points = vec![
                        NavPoint {
                            tile: lo,
                            point_mm: start,
                        },
                        NavPoint {
                            tile: lo,
                            point_mm: flight,
                        },
                        NavPoint {
                            tile: None,
                            point_mm: hole,
                        },
                        NavPoint {
                            tile: up,
                            point_mm: exit,
                        },
                    ];
                }
            }
            PortalKind::Tram { .. } => {}
        }
        portals.push(NavPortal {
            portal: index,
            kind: p.kind.edge_kind(),
            a,
            b,
            points,
        });
    }
    NavInput { tiles, portals }
}

#[cfg(test)]
mod tests {
    use super::*;
    use city_nav::NavSettings;

    /// Plan §9.2/§9.3: Die Vorzone liegt in der Türvorzone und reicht am
    /// Gehweg-Übergang (ohne Wand) für den Radius plus eine Zelle.
    #[test]
    fn apron_constants() {
        const { assert!(WALL_THICKNESS_MM / 2 + NAV_APRON_MM <= crate::walls::DOOR_APRON_MM) };
        let nav = NavSettings::default();
        let mm = |m: f32| meters_to_mm(f64::from(m));
        assert!(NAV_APRON_MM >= mm(nav.agent_radius) + mm(nav.cell_size));
    }

    /// Gedrehte Treppe (`AlongX`), die `mini` nicht hat: die erste
    /// `AlongZ`-Treppe aus `mini`, an der Diagonale x ↔ z gespiegelt. Treppenpunkte,
    /// Rampen, Rampen-Dreiecke und Podest müssen gespiegelt herauskommen; im
    /// Raster sind Antritt und Lauf 2 oben begehbar und verbunden.
    #[test]
    fn along_x_stair_mirrors_along_z() {
        use city_nav::{AgentShape, NavBackend};
        use city_nav_grid::{GridBackend, GridView};
        let reg = city_content::Registry::load_dir(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"),
        )
        .expect("Content muss laden");
        let gb = crate::build(
            reg.district("mini").unwrap(),
            reg.district_layout("mini").unwrap(),
        );
        let st = gb
            .stairs
            .iter()
            .find(|s| s.axis == WallAxis::AlongZ)
            .unwrap();
        let tr = |r: PlanRect| PlanRect::new(r.y0, r.x0, r.y1, r.x1);
        let tp = |p: [i32; 3]| [p[2], p[1], p[0]];
        let rot = Stair {
            axis: WallAxis::AlongX,
            footprint: tr(st.footprint),
            stairwell: tr(st.stairwell),
            ..st.clone()
        };
        assert_eq!(stair_points(&rot), stair_points(st).map(tp));
        let ramps = stair_ramps(st);
        assert_eq!(stair_ramps(&rot), ramps.map(|(a, b)| (tp(a), tp(b))));
        let corners = |input: &NavBuildInput, f: &dyn Fn([i32; 3]) -> [i32; 3]| {
            let mut v: Vec<[i32; 3]> = input
                .vertices
                .iter()
                .map(|p| f([p.x, p.y, p.z].map(|c| meters_to_mm(f64::from(c)))))
                .collect();
            v.sort_unstable();
            v
        };
        for (from, to) in ramps {
            let (mut z, mut x) = (NavBuildInput::default(), NavBuildInput::default());
            push_ramp(&mut z, from, to, WallAxis::AlongZ);
            push_ramp(&mut x, tp(from), tp(to), WallAxis::AlongX);
            assert_eq!(corners(&z, &|p| p), corners(&x, &tp));
            // Je Laufende zwei Ecken mit dessen Höhe.
            for end in [from, to] {
                let at_end = corners(&x, &|p| p)
                    .into_iter()
                    .filter(|q| q[0] == tp(end)[0])
                    .collect::<Vec<_>>();
                assert_eq!(at_end.len(), 2, "{end:?}");
                assert!(at_end.iter().all(|q| q[1] == end[1]), "{at_end:?}");
            }
        }
        let landing = |s: &Stair| {
            s.boxes()
                .into_iter()
                .filter(|b| b.kind == BoxKind::Landing)
                .map(|b| (b.plan(), b.max_mm[1]))
                .collect::<Vec<_>>()
        };
        let mirrored: Vec<_> = landing(st).into_iter().map(|(r, h)| (tr(r), h)).collect();
        assert_eq!(landing(&rot), mirrored);
        assert_eq!(mirrored.len(), 1);

        // Raster: Treppenhaus ohne Fußabdruck, beide Rampen, Podest.
        let e = floor_elevation_mm(rot.floor);
        let mut input = NavBuildInput::default();
        for piece in floor_pieces(&rot.stairwell, &[rot.footprint]) {
            push_rect(&mut input, &piece, e);
        }
        for (from, to) in stair_ramps(&rot) {
            push_ramp(&mut input, from, to, rot.axis);
        }
        for (r, h) in landing(&rot) {
            push_rect(&mut input, &r, h);
        }
        let settings = NavSettings::default();
        let mesh = GridBackend.build(&input, &settings).unwrap();
        let view = GridView::decode(&mesh).unwrap();
        let [start, flight, hole, _] = stair_points(&rot);
        assert!(view.is_walkable_point(start) && view.is_walkable_point(flight));
        assert!(!view.is_walkable_point(hole));
        let agent = AgentShape {
            radius: settings.agent_radius,
            height: settings.agent_height,
        };
        let to_world = crate::coords::mm_to_world;
        assert!(
            GridBackend
                .find_path(&mesh, to_world(start), to_world(flight), &agent)
                .is_some()
        );
    }

    #[test]
    fn rect_triangles_face_up() {
        let mut input = NavBuildInput::default();
        push_rect(&mut input, &PlanRect::new(-1_000, -2_000, 500, 0), 3_000);
        assert_eq!(input.vertices.len(), 4);
        for t in &input.triangles {
            let p = t.map(|i| input.vertices[i as usize]);
            let (u, v) = (
                (p[1].x - p[0].x, p[1].z - p[0].z),
                (p[2].x - p[0].x, p[2].z - p[0].z),
            );
            // y-Komponente von (b − a) × (c − a).
            assert!(u.1 * v.0 - u.0 * v.1 > 0.0, "{t:?}");
        }
    }
}
