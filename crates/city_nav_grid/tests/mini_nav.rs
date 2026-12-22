//! Abnahmetests auf `mini` mit Möbeln (Aufgabe 3.2, Issue #117).
//!
//! Eingabe aus `city_graybox::nav_input`, gebaut mit [`GridBackend`]. Feste
//! Stücke (Treppe oben, Zugangspunkt → Slot) sind nie Teil eines
//! `find_path`-Wegs und werden getrennt geprüft (`stair_handover_geometry`).
//!
//! **Vorläufig bis Peters Bestätigung** (Notiz 0036, empfohlene Varianten):
//! [`SLOT_POINT_FIRST`] (P2) und [`STAIR_CHECK_BEHIND_MM`] /
//! [`CHECK_ALL_STAIRWELLS`] (P3). Ein Umschwenken ändert nur diese Konstanten.

use city_content::Registry;
use city_graybox::coords::{floor_elevation_mm, meters_to_mm, mm_to_world};
use city_graybox::placement::PORTAL_ACCESS_MM;
use city_graybox::{Furnishing, Graybox, NavInput, NavPortal, PlanRect, Space, WallAxis};
use city_nav::{AgentShape, EdgeKind, NavBackend, NavMeshData, NavSettings, TileId, Vec3};
use city_nav_grid::{CellState, GridBackend, GridView};
use std::collections::BTreeMap;
use std::path::Path;

/// **[P2, vorläufig]** Variante (a): Ziel eines Slots ist immer der erste
/// Zugangspunkt (`access_mm`), der begehbar ist und von allen Portalpunkten
/// der Kachel erreicht wird (wie Regel 5). `true` wäre Variante (b): erst
/// den Slot-Punkt selbst versuchen, wenn er begehbar und erreichbar ist.
const SLOT_POINT_FIRST: bool = false;

/// **[P3, vorläufig]** Variante (a): Prüfpunkt `S` mindestens so weit hinter
/// dem Treppen-Fußabdruck (Ende mit größerer Koordinate).
const STAIR_CHECK_BEHIND_MM: i32 = 500;

/// **[P3, vorläufig]** Variante (a): den Prüfpunkt in allen Orten mit Treppe
/// prüfen; `false` wäre Variante (b): nur die wörtlichen Fälle
/// (`a_stairs_0`, `b_stairs_0`, `c_stairs_0`), die übrigen über Abnahme 1.
const CHECK_ALL_STAIRWELLS: bool = true;

struct Mini {
    gb: Graybox,
    furn: Furnishing,
    spaces: Vec<Space>,
    input: NavInput,
    meshes: BTreeMap<TileId, NavMeshData>,
    views: BTreeMap<TileId, GridView>,
}

fn registry() -> Registry {
    Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content muss laden und die Validierung bestehen")
}

fn setup() -> Mini {
    let reg = registry();
    let def = reg.district("mini").expect("Viertel `mini` fehlt");
    let layout = reg.district_layout("mini").expect("Layout `mini` fehlt");
    let (gb, furn) = city_graybox::furnish_registry(&reg, "mini").unwrap();
    assert!(furn.findings.is_empty(), "{:?}", furn.findings);
    let input = city_graybox::nav_input(def, layout, &gb, &furn);
    let (spaces, _) = city_graybox::spaces(def, layout);
    let settings = NavSettings::default();
    let mut meshes = BTreeMap::new();
    let mut views = BTreeMap::new();
    for t in &input.tiles {
        let mesh = GridBackend
            .build(&t.input, &settings)
            .unwrap_or_else(|e| panic!("{}: {e}", t.key));
        views.insert(t.tile, GridView::decode(&mesh).unwrap());
        meshes.insert(t.tile, mesh);
    }
    Mini {
        gb,
        furn,
        spaces,
        input,
        meshes,
        views,
    }
}

fn agent() -> AgentShape {
    let s = NavSettings::default();
    AgentShape {
        radius: s.agent_radius,
        height: s.agent_height,
    }
}

fn mm(p: Vec3) -> [i32; 3] {
    [p.x, p.y, p.z].map(|c| meters_to_mm(f64::from(c)))
}

impl Mini {
    fn key(&self, tile: TileId) -> &str {
        &self
            .input
            .tiles
            .iter()
            .find(|t| t.tile == tile)
            .unwrap()
            .key
    }

    fn tile_of(&self, key: &str) -> TileId {
        self.input.tiles.iter().find(|t| t.key == key).unwrap().tile
    }

    fn space(&self, tile: TileId) -> &Space {
        self.spaces
            .iter()
            .find(|s| s.place.raw() == tile.0)
            .unwrap()
    }

    /// Weg in der Kachel, geprüft mit [`assert_path_on_walkable`]; `None`
    /// ohne Weg. Im Ergebnis tragen die Endpunkte die Zellhöhe (auf der
    /// Rampe weicht sie bis `max_step` vom Portalpunkt ab).
    fn path(&self, tile: TileId, a: [i32; 3], b: [i32; 3]) -> Option<Vec<[i32; 3]>> {
        let p = GridBackend.find_path(
            &self.meshes[&tile],
            mm_to_world(a),
            mm_to_world(b),
            &agent(),
        )?;
        let pts: Vec<[i32; 3]> = p.points.iter().map(|&v| mm(v)).collect();
        let label = format!("{} {a:?} → {b:?}", self.key(tile));
        // Endpunkte im Grundriss exakt, Höhe = Zellhöhe (Notiz 0036).
        let view = &self.views[&tile];
        let on_cell = |q: [i32; 3]| {
            let h = view.height_mm(view.cell_at(q[0], q[2]).unwrap());
            [q[0], h.unwrap(), q[2]]
        };
        assert_eq!(pts.first(), Some(&on_cell(a)), "{label}");
        assert_eq!(pts.last(), Some(&on_cell(b)), "{label}");
        assert_path_on_walkable(&self.views[&tile], &pts, &label);
        Some(pts)
    }

    fn walkable(&self, tile: TileId, p: [i32; 3]) -> bool {
        self.views[&tile].is_walkable_point(p)
    }

    /// Portalpunkte einer Kachel (Punkte mit `tile == T`).
    fn portal_points(&self, tile: TileId) -> Vec<(&NavPortal, [i32; 3])> {
        self.input
            .portals
            .iter()
            .flat_map(|p| p.points.iter().map(move |pt| (p, pt)))
            .filter(|(_, pt)| pt.tile == Some(tile))
            .map(|(p, pt)| (p, pt.point_mm))
            .collect()
    }

    /// **[P2]** Ziel eines Slots in der Kachel (siehe [`SLOT_POINT_FIRST`]).
    fn slot_target(
        &self,
        tile: TileId,
        point_mm: [i32; 3],
        access: &[[i32; 2]],
        y: i32,
        starts: &[[i32; 3]],
    ) -> Option<[i32; 3]> {
        let reached = |p: [i32; 3]| {
            self.walkable(tile, p) && starts.iter().all(|&s| self.path(tile, s, p).is_some())
        };
        if SLOT_POINT_FIRST && reached(point_mm) {
            return Some(point_mm);
        }
        access.iter().map(|&[x, z]| [x, y, z]).find(|&p| reached(p))
    }
}

/// Jeder Punkt liegt auf einer begehbaren Zelle, jedes Teilstück auf
/// begehbaren, stufenverbundenen Zellen.
fn assert_path_on_walkable(view: &GridView, path: &[[i32; 3]], label: &str) {
    for &p in path {
        assert!(view.is_walkable_point(p), "{label}: Punkt {p:?}");
    }
    for w in path.windows(2) {
        let (a, b) = ([w[0][0], w[0][2]], [w[1][0], w[1][2]]);
        assert!(
            view.segment_walkable(a, b),
            "{label}: Teilstück {a:?} → {b:?}"
        );
    }
}

/// Abnahme 1: In jeder Kachel ein Weg von jedem Portalpunkt zu jedem anderen
/// (beide Richtungen) und zum Ziel jedes Slots (**[P2]**).
#[test]
fn every_portal_reaches_every_portal_and_slot() {
    let m = setup();
    let (mut points, mut pairs, mut slots, mut by_kind) = (0, 0, 0, BTreeMap::new());
    for t in &m.input.tiles {
        let pts = m.portal_points(t.tile);
        points += pts.len();
        for (p, _) in &pts {
            *by_kind.entry(format!("{:?}", p.kind)).or_insert(0) += 1;
        }
        for (i, &(_, a)) in pts.iter().enumerate() {
            for &(_, b) in &pts[i + 1..] {
                pairs += 1;
                for (from, to) in [(a, b), (b, a)] {
                    assert!(
                        m.path(t.tile, from, to).is_some(),
                        "{}: kein Weg {from:?} → {to:?}",
                        t.key
                    );
                }
            }
        }
        let starts: Vec<[i32; 3]> = pts.iter().map(|&(_, p)| p).collect();
        for pl in m.furn.placements.iter().filter(|p| p.place == t.place) {
            let y = floor_elevation_mm(pl.floor);
            for s in &pl.slots {
                slots += 1;
                assert!(
                    m.slot_target(t.tile, s.point_mm, &s.access_mm, y, &starts)
                        .is_some(),
                    "{}: Slot {}.{} ohne erreichbaren Zugangspunkt",
                    t.key,
                    pl.object,
                    s.slot
                );
            }
        }
    }
    println!("{points} Portalpunkte {by_kind:?}, {pairs} Paare, {slots} Slots");
    // Vorab gezählt: 120 Tür-, 26 Gehweg-, 21 Treppenpunkte.
    assert_eq!(points, 167);
    assert_eq!(by_kind["Door"] + by_kind.get("Passage").unwrap_or(&0), 120);
    assert_eq!(by_kind["Sidewalk"], 26);
    assert_eq!(by_kind["Stairs"], 21);
    assert_eq!(pairs, 174);
    assert!(slots > 0);
}

/// Jeder Regel-5-Zugangspunkt eines Portals (0,45 m vor der Türmitte im Ort)
/// ist begehbar und mit der Türmitte verbunden; Antritt und Austritt sind
/// begehbar.
#[test]
fn validator_access_points_are_walkable() {
    let m = setup();
    let mut checked = 0;
    for p in &m.input.portals {
        match p.kind {
            EdgeKind::Door | EdgeKind::Passage | EdgeKind::Sidewalk => {
                for pt in &p.points {
                    let tile = pt.tile.unwrap();
                    let rect = m.space(tile).rect;
                    let [x, y, z] = pt.point_mm;
                    let along_x = match m.gb.openings.iter().find(|o| o.portal == p.portal) {
                        Some(o) => o.edge.axis == WallAxis::AlongX,
                        None => rect.y0 == z || rect.y1 == z,
                    };
                    for d in [-PORTAL_ACCESS_MM, PORTAL_ACCESS_MM] {
                        let q = if along_x {
                            [x, y, z + d]
                        } else {
                            [x + d, y, z]
                        };
                        if !(rect.x0 < q[0] && q[0] < rect.x1 && rect.y0 < q[2] && q[2] < rect.y1) {
                            continue;
                        }
                        checked += 1;
                        assert!(m.walkable(tile, q), "{}: {q:?}", m.key(tile));
                        assert!(
                            m.path(tile, pt.point_mm, q).is_some(),
                            "{}: {q:?}",
                            m.key(tile)
                        );
                    }
                }
            }
            EdgeKind::Stairs => {
                for i in [0, 3] {
                    let pt = p.points[i];
                    checked += 1;
                    assert!(m.walkable(pt.tile.unwrap(), pt.point_mm), "{pt:?}");
                }
            }
            _ => {}
        }
    }
    // Je Tür- und Gehweg-Punkt genau ein Zugangspunkt im eigenen Ort, je
    // Treppe Antritt und Austritt.
    assert_eq!(checked, 120 + 26 + 2 * 7);
}

/// Fußabdruck der Treppe in einem Ort (eigener Aufgang oder Loch von unten;
/// gestapelte Treppen haben denselben Fußabdruck).
fn stair_of(m: &Mini, tile: TileId) -> Option<&city_graybox::Stair> {
    m.gb.stairs
        .iter()
        .find(|st| st.lower.raw() == tile.0 || st.upper.raw() == tile.0)
}

/// Zellen aller Teilstücke eines Wegs (Supercover, wie die Sichtlinie).
fn path_cells(view: &GridView, path: &[[i32; 3]]) -> Vec<usize> {
    path.windows(2)
        .flat_map(|w| {
            view.segment_cells([w[0][0], w[0][2]], [w[1][0], w[1][2]])
                .expect("Teilstück im Raster")
        })
        .collect()
}

/// Der Weg läuft durch den Gang neben der Treppe: Alle Zellen seiner
/// Teilstücke liegen auf Bodenhöhe `e`, und mindestens eine liegt längs der
/// Achse im Bereich des Fußabdrucks und quer dazu auf der Gangseite (die
/// Treppe steht an der Wand mit der größeren Querkoordinate).
fn passes_beside(view: &GridView, st: &city_graybox::Stair, e: i32, path: &[[i32; 3]]) -> bool {
    let fp = st.footprint;
    let cells = path_cells(view, path);
    let flat = cells.iter().all(|&c| view.height_mm(c) == Some(e));
    let beside = cells.iter().any(|&c| {
        let [x, z] = view.center_mm(c);
        match st.axis {
            WallAxis::AlongZ => fp.y0 < z && z < fp.y1 && x < fp.x0,
            WallAxis::AlongX => fp.x0 < x && x < fp.x1 && z < fp.y0,
        }
    });
    flat && beside
}

/// Abnahme 2: In jedem Treppenhaus ein Weg an der Treppe vorbei (**[P3]**).
#[test]
fn stairwells_pass_the_stair() {
    let m = setup();
    let door_to = |tile: TileId, prefix: &str| -> Vec<[i32; 3]> {
        m.input
            .portals
            .iter()
            .filter(|p| p.kind == EdgeKind::Door)
            .filter(|p| {
                let other = if p.a.raw() == tile.0 { p.b } else { p.a };
                (p.a.raw() == tile.0 || p.b.raw() == tile.0)
                    && m.key(TileId(other.raw())).starts_with(prefix)
            })
            .map(|p| p.points[0].point_mm)
            .collect()
    };
    // Wörtlich: Haustür → Hoftür; in `c_stairs_0` Haustür → Wohnungstüren.
    for (key, yard) in [
        ("a_stairs_0", "backyard"),
        ("b_stairs_0", "backyard"),
        ("c_stairs_0", "c_flat"),
    ] {
        let tile = m.tile_of(key);
        let [house] = door_to(tile, "sidewalk")[..] else {
            panic!("{key}: genau eine Haustür erwartet");
        };
        let targets = door_to(tile, yard);
        assert!(!targets.is_empty(), "{key}");
        let st = stair_of(&m, tile).unwrap();
        let view = &m.views[&tile];
        let e = floor_elevation_mm(m.space(tile).floor);
        for to in targets {
            let path = m
                .path(tile, house, to)
                .unwrap_or_else(|| panic!("{key}: {to:?}"));
            assert!(
                passes_beside(view, st, e, &path),
                "{key}: Weg {path:?} läuft nicht durch den Gang neben der Treppe"
            );
        }
        // Gegenprobe: Der Weg Antritt → Lauf 2 oben geht über die Treppe und
        // erfüllt die Bedingung nicht.
        let p = m
            .input
            .portals
            .iter()
            .find(|p| p.portal == st.portal)
            .unwrap();
        let (lo, start, flight) = (
            TileId(st.lower.raw()),
            p.points[0].point_mm,
            p.points[1].point_mm,
        );
        let up_the_stair = m.path(lo, start, flight).unwrap();
        let e_lo = floor_elevation_mm(st.floor);
        assert!(!passes_beside(&m.views[&lo], st, e_lo, &up_the_stair));
    }
    let mut checked = 0;
    for t in &m.input.tiles {
        let Some(st) = stair_of(&m, t.tile) else {
            continue;
        };
        if !CHECK_ALL_STAIRWELLS
            && !["a_stairs_0", "b_stairs_0", "c_stairs_0"].contains(&t.key.as_str())
        {
            continue;
        }
        let view = &m.views[&t.tile];
        let e = floor_elevation_mm(m.space(t.tile).floor);
        let fp = st.footprint;
        let behind = |c: [i32; 2]| match st.axis {
            WallAxis::AlongZ => c[1] >= fp.y1 + STAIR_CHECK_BEHIND_MM,
            WallAxis::AlongX => c[0] >= fp.x1 + STAIR_CHECK_BEHIND_MM,
        };
        let s = (0..view.len())
            .find(|&i| {
                view.state(i) == CellState::Walkable
                    && view.height_mm(i) == Some(e)
                    && behind(view.center_mm(i))
            })
            .map(|i| {
                let [x, z] = view.center_mm(i);
                [x, e, z]
            })
            .unwrap_or_else(|| panic!("{}: kein Prüfpunkt hinter der Treppe", t.key));
        let mut starts: Vec<[i32; 3]> = m
            .portal_points(t.tile)
            .into_iter()
            .filter(|(p, _)| p.kind == EdgeKind::Door)
            .map(|(_, p)| p)
            .collect();
        if starts.is_empty() {
            // Keller: vom Antritt.
            starts = m
                .input
                .portals
                .iter()
                .filter(|p| p.kind == EdgeKind::Stairs && p.points[0].tile == Some(t.tile))
                .map(|p| p.points[0].point_mm)
                .collect();
        }
        assert!(!starts.is_empty(), "{}", t.key);
        for from in starts {
            assert!(
                m.path(t.tile, from, s).is_some(),
                "{}: {from:?} → S {s:?}",
                t.key
            );
        }
        // Gangzeile in der Mitte des Fußabdrucks: begehbare Zellen auf e.
        let mid = match st.axis {
            WallAxis::AlongZ => (fp.y0 + fp.y1) / 2,
            WallAxis::AlongX => (fp.x0 + fp.x1) / 2,
        };
        let row = (0..view.len())
            .filter(|&i| {
                let c = view.center_mm(i);
                let along = if st.axis == WallAxis::AlongZ {
                    c[1]
                } else {
                    c[0]
                };
                view.state(i) == CellState::Walkable
                    && view.height_mm(i) == Some(e)
                    && along.div_euclid(100) == mid.div_euclid(100)
            })
            .count();
        println!("{}: S {s:?}, Gangzeile {row} Zellen", t.key);
        assert!(row >= 1, "{}: kein Gang neben der Treppe", t.key);
        if t.key.contains("_stairs_") {
            // Gang 1,4 m zwischen Westwand und Treppe: 8 Zellen (Notiz 0036).
            assert_eq!(row, 8, "{}", t.key);
        }
        checked += 1;
    }
    assert_eq!(checked, if CHECK_ALL_STAIRWELLS { 10 } else { 3 });
}

/// Die vier Treppenpunkte je Treppe: Höhen, Lage auf `stair_ramps`, Antritt
/// → Lauf 2 oben in der unteren Kachel verbunden, Lochkante in keiner
/// Kachel begehbar, Austritt in der oberen begehbar.
#[test]
fn stair_handover_geometry() {
    let m = setup();
    assert_eq!(m.gb.stairs.len(), 7);
    for st in &m.gb.stairs {
        let p = m
            .input
            .portals
            .iter()
            .find(|p| p.portal == st.portal)
            .unwrap();
        assert_eq!(p.kind, EdgeKind::Stairs);
        let (lo, up) = (TileId(st.lower.raw()), TileId(st.upper.raw()));
        let tiles: Vec<_> = p.points.iter().map(|pt| pt.tile).collect();
        assert_eq!(tiles, vec![Some(lo), Some(lo), None, Some(up)]);
        let [start, flight, hole, exit] = [0, 1, 2, 3].map(|i| p.points[i].point_mm);
        let e = floor_elevation_mm(st.floor);
        assert_eq!(
            [start[1], flight[1], hole[1], exit[1]],
            [e, e + 2_636, e + 3_000, e + 3_000]
        );
        let [_, (r2_from, r2_to)] = city_graybox::colliders::stair_ramps(st);
        assert_eq!(hole, r2_to, "Lochkante = oberes Ende von Lauf 2");
        // Lauf 2 oben liegt auf der Rampe (Höhe linear, auf mm gerundet).
        let (u, uf, ut) = match st.axis {
            WallAxis::AlongZ => (flight[2], r2_from[2], r2_to[2]),
            WallAxis::AlongX => (flight[0], r2_from[0], r2_to[0]),
        };
        let lane = |q: [i32; 3]| {
            if st.axis == WallAxis::AlongZ {
                q[0]
            } else {
                q[2]
            }
        };
        assert_eq!(lane(flight), lane(r2_to));
        assert!(ut.min(uf) <= u && u <= ut.max(uf));
        let h = f64::from(r2_from[1])
            + f64::from(r2_to[1] - r2_from[1]) * f64::from(u - uf) / f64::from(ut - uf);
        assert!((f64::from(flight[1]) - h).abs() <= 0.5, "{flight:?} {h}");
        // Austritt: 0,45 m vor der Lochkante auf derselben Lauflinie.
        assert_eq!(lane(exit), lane(hole));
        assert!(m.walkable(lo, start) && m.walkable(lo, flight) && m.walkable(up, exit));
        assert!(!m.walkable(lo, hole) && !m.walkable(up, hole));
        assert!(m.path(lo, start, flight).is_some(), "{}", m.key(lo));
        assert!(m.path(lo, flight, start).is_some(), "{}", m.key(lo));
    }
}

/// Abnahme 3a: Zweimal bauen ergibt bitgleiche Netze.
#[test]
fn build_is_bitwise_deterministic() {
    let m = setup();
    let settings = NavSettings::default();
    for t in &m.input.tiles {
        let again = GridBackend.build(&t.input, &settings).unwrap();
        let first = &m.meshes[&t.tile];
        assert_eq!(
            (again.version, &again.backend),
            (first.version, &first.backend)
        );
        assert!(again.payload == first.payload, "{}", t.key);
    }
}

/// Abnahme 3b: `rebuild_tile` auf dem Netz eines Nachbarn ergibt dasselbe
/// wie `build`; fremdes Backend bzw. falsche Version → `Err`, Netz
/// unverändert.
#[test]
fn rebuild_tile_equals_build() {
    let m = setup();
    let inputs: BTreeMap<TileId, _> = m.input.tiles.iter().map(|t| (t.tile, &t.input)).collect();
    let mut pairs = 0;
    for p in &m.input.portals {
        let (a, b) = (TileId(p.a.raw()), TileId(p.b.raw()));
        if !inputs.contains_key(&a) || !inputs.contains_key(&b) {
            continue;
        }
        for (x, y) in [(a, b), (b, a)] {
            let mut mesh = m.meshes[&y].clone();
            GridBackend.rebuild_tile(&mut mesh, x, inputs[&x]).unwrap();
            let fresh = &m.meshes[&x];
            assert_eq!(
                (mesh.version, &mesh.backend),
                (fresh.version, &fresh.backend)
            );
            assert!(mesh.payload == fresh.payload, "{} ← {}", m.key(y), m.key(x));
            pairs += 1;
        }
    }
    assert!(pairs >= 2 * 80, "{pairs}");
    let (a, b) = (m.input.tiles[0].tile, m.input.tiles[1].tile);
    for broken in [
        NavMeshData {
            backend: "recast".into(),
            ..m.meshes[&b].clone()
        },
        NavMeshData {
            version: m.meshes[&b].version + 1,
            ..m.meshes[&b].clone()
        },
    ] {
        let mut mesh = broken.clone();
        assert!(GridBackend.rebuild_tile(&mut mesh, a, inputs[&a]).is_err());
        assert_eq!(
            (mesh.version, &mesh.backend),
            (broken.version, &broken.backend)
        );
        assert!(mesh.payload == broken.payload);
    }
}

/// Abnahme 5: `nearest_walkable` aus jeder Möbel-Box heraus gleich der
/// Brute-Force-Suche nach `(d², idx)` über alle begehbaren Zellen; ist der
/// Startpunkt selbst begehbar, der Punkt selbst (Vertrag von `nearest_walkable`).
#[test]
fn nearest_walkable_from_every_furniture_box() {
    let m = setup();
    assert!(!m.furn.boxes.is_empty());
    let (mut boxes, mut itself) = (0, 0);
    for f in &m.furn.boxes {
        let tile = TileId(f.place.raw());
        let view = &m.views[&tile];
        let y = floor_elevation_mm(f.floor);
        let p = [
            (f.min_mm[0] + f.max_mm[0]).div_euclid(2),
            y,
            (f.min_mm[2] + f.max_mm[2]).div_euclid(2),
        ];
        let got = GridBackend
            .nearest_walkable(&m.meshes[&tile], mm_to_world(p))
            .map(mm);
        let expected = if view.is_walkable_point(p) {
            itself += 1;
            Some(p)
        } else {
            (0..view.len())
                .filter(|&i| view.state(i) == CellState::Walkable)
                .map(|i| {
                    let [x, z] = view.center_mm(i);
                    let h = view.height_mm(i).unwrap();
                    let d = [x - p[0], h - p[1], z - p[2]].map(i64::from);
                    ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2], i), [x, h, z])
                })
                .min_by_key(|&(key, _)| key)
                .map(|(_, q)| q)
        };
        assert_eq!(got, expected, "{} in {}", f.object, m.key(tile));
        // Ein anderer Punkt als der Start liegt nie echt in der Grundfläche
        // (dort ist geschnitten).
        let r = PlanRect::new(f.min_mm[0], f.min_mm[2], f.max_mm[0], f.max_mm[2]);
        if let Some(q) = got
            && q != p
        {
            assert!(
                !strictly_inside(&r, q),
                "{} in {}: {q:?}",
                f.object,
                m.key(tile)
            );
        }
        boxes += 1;
    }
    println!("{boxes} Möbel-Boxen, davon {itself} mit begehbarem Startpunkt");
}

fn strictly_inside(r: &PlanRect, q: [i32; 3]) -> bool {
    r.x0 < q[0] && q[0] < r.x1 && r.y0 < q[2] && q[2] < r.y1
}

/// Kein sperrendes Möbel verschwindet aus dem Raster: Jede Grundfläche
/// (**[P1]** über `blocks_nav`) enthält echt mindestens eine Zellmitte, und
/// diese Zelle ist nicht begehbar. Ein Möbel, das keine Zellmitte enthält
/// (eine Seite ≤ 0,1 m, je nach Lage), wäre für die Navigation unsichtbar
/// (Notiz 0036, „Grenzen“). Die Ladeprüfung lehnt solche Maße seit #140 ab
/// (`MIN_FOOTPRINT_SIDE_MM`); dieser Test prüft die Folge am Raster.
#[test]
fn every_blocking_furniture_box_clears_a_cell() {
    let m = setup();
    let mut checked = 0;
    for f in m.furn.boxes.iter().filter(|f| city_graybox::blocks_nav(f)) {
        let tile = TileId(f.place.raw());
        let view = &m.views[&tile];
        let y = floor_elevation_mm(f.floor);
        let r = PlanRect::new(f.min_mm[0], f.min_mm[2], f.max_mm[0], f.max_mm[2]);
        let inside: Vec<usize> = (0..view.len())
            .filter(|&i| {
                let [x, z] = view.center_mm(i);
                strictly_inside(&r, [x, y, z])
            })
            .collect();
        assert!(
            !inside.is_empty(),
            "{} in {}: {r:?} enthält keine Zellmitte",
            f.object,
            m.key(tile)
        );
        assert!(
            inside.iter().all(|&i| view.state(i) != CellState::Walkable),
            "{} in {}",
            f.object,
            m.key(tile)
        );
        checked += 1;
    }
    println!("{checked} sperrende Möbel-Boxen leeren je mindestens eine Zelle");
    assert!(checked > 0);
}
