//! Nav-Eingabe des Mini-Viertels (Aufgabe 3.2, Notiz 0036): Kacheln je Ort,
//! Schwellen, Treppenflächen und Portalpunkte. Ohne `city_nav_grid`; die
//! Wege prüft `city_nav_grid/tests/mini_nav.rs`.

use city_content::{DistrictDef, DistrictLayout, PortalKind, Registry};
use city_graybox::coords::{floor_elevation_mm, meters_to_mm};
use city_graybox::walls::{DOOR_APRON_MM, WALL_THICKNESS_MM};
use city_graybox::{
    Furnishing, Graybox, NAV_APRON_MM, NavInput, NavTile, PlanRect, WallAxis, nav_input,
};
use city_nav::{EdgeKind, NavSettings, TileId};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

fn registry() -> Registry {
    Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content muss laden und die Validierung bestehen")
}

fn mini(reg: &Registry) -> (&DistrictDef, &DistrictLayout) {
    (
        reg.district("mini").expect("Viertel `mini` fehlt"),
        reg.district_layout("mini").expect("Layout `mini` fehlt"),
    )
}

/// Graubox, Möblierung und Nav-Eingabe mit bzw. ohne Möbel.
fn setup(reg: &Registry, with_furniture: bool) -> (Graybox, Furnishing, NavInput) {
    let (def, layout) = mini(reg);
    let (gb, furn) = city_graybox::furnish_registry(reg, "mini").unwrap();
    let furn = if with_furniture {
        furn
    } else {
        Furnishing::default()
    };
    let input = nav_input(def, layout, &gb, &furn);
    (gb, furn, input)
}

/// Ecke in ganzen mm (exakt, siehe `rounds_trip_exactly`).
fn mm(v: f32) -> i32 {
    meters_to_mm(f64::from(v))
}

/// Ein Rechteck der Eingabe: je vier Ecken in der Reihenfolge von
/// `push_rect` (`(x0,z0) (x0,z1) (x1,z0) (x1,z1)`), mit Eckhöhen.
struct Quad {
    rect: PlanRect,
    heights: [i32; 4],
}

impl Quad {
    fn is_flat(&self) -> bool {
        self.heights.iter().all(|&h| h == self.heights[0])
    }
}

fn quads(tile: &NavTile) -> Vec<Quad> {
    let v = &tile.input.vertices;
    assert_eq!(v.len() % 4, 0);
    assert_eq!(tile.input.triangles.len() * 2, v.len());
    v.chunks(4)
        .enumerate()
        .map(|(n, c)| {
            let b = 4 * n as u32;
            assert_eq!(tile.input.triangles[2 * n], [b, b + 1, b + 2]);
            assert_eq!(tile.input.triangles[2 * n + 1], [b + 2, b + 1, b + 3]);
            let (x0, z0, x1, z1) = (mm(c[0].x), mm(c[0].z), mm(c[3].x), mm(c[3].z));
            assert_eq!(
                (mm(c[1].x), mm(c[1].z), mm(c[2].x), mm(c[2].z)),
                (x0, z1, x1, z0)
            );
            Quad {
                rect: PlanRect::new(x0, z0, x1, z1),
                heights: [mm(c[0].y), mm(c[1].y), mm(c[2].y), mm(c[3].y)],
            }
        })
        .collect()
}

/// Je Ort mit Rechteck genau eine Kachel, `TileId == PlaceId`, sortiert.
#[test]
fn one_tile_per_place() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    let (_, _, input) = setup(&reg, true);
    let (spaces, _) = city_graybox::spaces(def, layout);
    assert_eq!(input.tiles.len(), 75);
    assert_eq!(input.tiles.len(), spaces.len());
    for w in input.tiles.windows(2) {
        assert!(w[0].place < w[1].place);
    }
    for t in &input.tiles {
        assert_eq!(t.tile, TileId(t.place.raw()));
        assert!(spaces.iter().any(|s| s.place == t.place && s.key == t.key));
        assert!(!t.input.triangles.is_empty(), "{}", t.key);
    }
}

/// Alle Dreiecke zeigen nach oben (`n_y > 0`), alle Ecken sind endlich und
/// kommen über `f32` exakt auf ihre mm zurück.
#[test]
fn rounds_trip_exactly() {
    let reg = registry();
    let (_, _, input) = setup(&reg, true);
    for t in &input.tiles {
        for p in &t.input.vertices {
            for c in [p.x, p.y, p.z] {
                assert!(c.is_finite());
                let back = (f64::from(mm(c)) / 1000.0) as f32;
                assert_eq!(back, c, "{}", t.key);
            }
        }
        for tri in &t.input.triangles {
            let p = tri.map(|i| t.input.vertices[i as usize]);
            let (ax, az) = (i64::from(mm(p[0].x)), i64::from(mm(p[0].z)));
            let (u, v) = (
                (i64::from(mm(p[1].x)) - ax, i64::from(mm(p[1].z)) - az),
                (i64::from(mm(p[2].x)) - ax, i64::from(mm(p[2].z)) - az),
            );
            assert!(u.1 * v.0 - u.0 * v.1 > 0, "{} {tri:?}", t.key);
        }
        quads(t);
    }
}

/// Punkt liegt in einem flachen Rechteck der Kachel auf Höhe `y`.
fn covered(tile: &NavTile, p: [i32; 3]) -> bool {
    quads(tile)
        .iter()
        .any(|q| q.is_flat() && q.heights[0] == p[1] && q.rect.contains_point(p[0], p[2]))
}

/// Türmitten und Gehweg-Positionen liegen in beiden Kacheln auf der Fläche.
#[test]
fn door_and_sidewalk_points_in_both_tiles() {
    let reg = registry();
    let (_, _, input) = setup(&reg, true);
    let (mut doors, mut sidewalks) = (0, 0);
    for p in &input.portals {
        if !matches!(
            p.kind,
            EdgeKind::Door | EdgeKind::Passage | EdgeKind::Sidewalk
        ) {
            continue;
        }
        assert_eq!(p.points.len(), 2, "Portal {}", p.portal);
        for (pt, place) in p.points.iter().zip([p.a, p.b]) {
            assert_eq!(pt.tile, Some(TileId(place.raw())));
            assert_eq!(pt.point_mm, p.points[0].point_mm);
            let tile = input.tile(place).unwrap();
            assert!(covered(tile, pt.point_mm), "{} {:?}", tile.key, pt);
        }
        match p.kind {
            EdgeKind::Sidewalk => sidewalks += 1,
            _ => doors += 1,
        }
    }
    assert_eq!((doors, sidewalks), (60, 13));
}

/// Kein Rechteck der Eingabe schneidet eine sperrende Möbel-Grundfläche
/// echt (**[P1]**: welche sperren, entscheidet allein `blocks_nav`).
#[test]
fn no_surface_under_furniture() {
    let reg = registry();
    let (gb, furn, input) = setup(&reg, true);
    assert!(!furn.boxes.is_empty());
    let floor_of: BTreeMap<_, _> = gb
        .boxes
        .iter()
        .filter_map(|b| b.place.map(|p| (p, b.floor)))
        .collect();
    for t in &input.tiles {
        let floor = floor_of[&t.place];
        for q in quads(t) {
            for f in furn
                .boxes
                .iter()
                .filter(|f| f.floor == floor && city_graybox::blocks_nav(f))
            {
                let r = PlanRect::new(f.min_mm[0], f.min_mm[2], f.max_mm[0], f.max_mm[2]);
                assert!(
                    !q.rect.overlaps(&r),
                    "{}: {:?} unter {}",
                    t.key,
                    q.rect,
                    f.object
                );
            }
        }
    }
}

/// Jede Fläche außerhalb des eigenen Rechtecks ist eine Schwelle: in der
/// Türvorzone einer Öffnung des Orts bzw. im Band ±0,9 m um einen
/// Gehweg-Übergang, und nur im Rechteck des Nachbarn.
#[test]
fn thresholds_stay_in_the_door_apron() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    let (gb, _, input) = setup(&reg, true);
    let (spaces, _) = city_graybox::spaces(def, layout);
    let rect: BTreeMap<_, _> = spaces.iter().map(|s| (s.place, s.rect)).collect();
    let mut thresholds = 0;
    for t in &input.tiles {
        let own = rect[&t.place];
        let mut zones: Vec<(PlanRect, PlanRect)> = gb
            .openings
            .iter()
            .filter(|o| o.a == t.place || o.b == t.place)
            .map(|o| {
                let other = if o.a == t.place { o.b } else { o.a };
                (o.apron(), rect[&other])
            })
            .collect();
        for p in &input.portals {
            if p.kind != EdgeKind::Sidewalk || (p.a != t.place && p.b != t.place) {
                continue;
            }
            let [x, _, z] = p.points[0].point_mm;
            let other = rect[&if p.a == t.place { p.b } else { p.a }];
            // Achse der Kante: quer zur Kante liegt die Position auf ihr.
            let along_x = own.y0 == z || own.y1 == z;
            let band = if along_x {
                PlanRect::new(x - 500, z - DOOR_APRON_MM, x + 500, z + DOOR_APRON_MM)
            } else {
                PlanRect::new(x - DOOR_APRON_MM, z - 500, x + DOOR_APRON_MM, z + 500)
            };
            zones.push((band, other));
        }
        for q in quads(t) {
            if own.contains_rect(&q.rect) {
                continue;
            }
            thresholds += 1;
            assert!(
                zones
                    .iter()
                    .any(|(z, other)| z.contains_rect(&q.rect) && other.contains_rect(&q.rect)),
                "{}: {:?} ist keine Schwelle",
                t.key,
                q.rect
            );
        }
    }
    // 60 Türen und 13 Gehweg-Übergänge, je beide Seiten (ohne Möbel in den
    // Vorzonen genau ein Stück je Seite).
    assert_eq!(thresholds, 2 * (60 + 13));
}

/// Treppen: Rampen-Enden auf e, e + 1,5 m und e + 3,0 m; unter dem
/// Fußabdruck liegen nur Läufe und Podest, kein Boden.
#[test]
fn stair_surfaces() {
    let reg = registry();
    let (_, _, input) = setup(&reg, true);
    let (gb, _, _) = setup(&reg, false);
    assert_eq!(gb.stairs.len(), 7);
    for t in &input.tiles {
        let qs = quads(t);
        let footprints: Vec<_> = gb
            .stairs
            .iter()
            .filter(|st| st.lower == t.place || st.upper == t.place)
            .collect();
        for q in qs.iter().filter(|q| q.is_flat()) {
            if !footprints.iter().any(|st| q.rect.overlaps(&st.footprint)) {
                continue;
            }
            // Nur das Podest einer Treppe aus diesem Ort, in ihrem Fußabdruck.
            let landing = gb.stairs.iter().any(|st| {
                st.lower == t.place
                    && st.footprint.contains_rect(&q.rect)
                    && q.heights[0] == floor_elevation_mm(st.floor) + 1_500
            });
            assert!(
                landing,
                "{}: Fläche {:?} auf {} im Fußabdruck",
                t.key, q.rect, q.heights[0]
            );
        }
        let ramps: Vec<_> = qs.iter().filter(|q| !q.is_flat()).collect();
        let lower: Vec<_> = gb.stairs.iter().filter(|st| st.lower == t.place).collect();
        assert_eq!(ramps.len(), 2 * lower.len(), "{}", t.key);
        for (st, pair) in lower.iter().zip(ramps.chunks(2)) {
            let e = floor_elevation_mm(st.floor);
            let mut ends: Vec<i32> = pair.iter().flat_map(|q| q.heights).collect();
            ends.sort_unstable();
            ends.dedup();
            assert_eq!(ends, vec![e, e + 1_500, e + 3_000], "{}", t.key);
            for q in pair.iter() {
                assert!(st.stairwell.contains_rect(&q.rect));
                assert_eq!(st.axis, WallAxis::AlongZ);
            }
            // Beide Läufe und das Podest reichen genau bis an die Treppenwände.
            let across = |q: &Quad| (q.rect.x0, q.rect.x1);
            let [first, second] = st.lanes();
            assert_eq!([across(&pair[0]), across(&pair[1])], [first, second]);
            // Genau ein Podest auf e + 1,5 m, quer über beide Läufe.
            let landings: Vec<_> = qs
                .iter()
                .filter(|q| q.is_flat() && q.heights[0] == e + 1_500)
                .filter(|q| st.footprint.contains_rect(&q.rect))
                .collect();
            assert_eq!(landings.len(), 1, "{}", t.key);
            assert_eq!(across(landings[0]), (second.0, first.1), "{}", t.key);
        }
    }
}

/// Notiz 0036 (Schwellen): Vorzone in der Türvorzone, mindestens Radius plus Zelle.
#[test]
fn apron_constants() {
    const { assert!(WALL_THICKNESS_MM / 2 + NAV_APRON_MM <= DOOR_APRON_MM) };
    let nav = NavSettings::default();
    assert!(NAV_APRON_MM >= mm(nav.agent_radius) + mm(nav.cell_size));
}

fn meters(mm: i32) -> String {
    format!("{:.2}", f64::from(mm) / 1000.0)
}

/// Snapshot ohne Möbel (unabhängig von den Möbelmaßen): je Kachel Schlüssel,
/// Dreiecke, Fläche, Höhenbereich; je Portal die Punkte.
#[test]
fn mini_nav_input_snapshot() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    let (_, _, input) = setup(&reg, false);
    let mut out = String::new();
    let total: usize = input.tiles.iter().map(|t| t.input.triangles.len()).sum();
    writeln!(out, "{} Kacheln, {total} Dreiecke", input.tiles.len()).unwrap();
    for t in &input.tiles {
        let qs = quads(t);
        let area: i64 = qs.iter().map(|q| q.rect.area()).sum();
        let lo = qs.iter().flat_map(|q| q.heights).min().unwrap();
        let hi = qs.iter().flat_map(|q| q.heights).max().unwrap();
        writeln!(
            out,
            "{:>3} {:<22} {:>3} Dreiecke {:>8} m²  y {} .. {}",
            t.tile.0,
            t.key,
            t.input.triangles.len(),
            format!("{:.2}", area as f64 / 1e6),
            meters(lo),
            meters(hi)
        )
        .unwrap();
    }
    let key = |p| layout.place_key(p).unwrap_or("?");
    for p in &input.portals {
        let kind = match def.portals[p.portal].kind {
            PortalKind::Door { .. } => "tür",
            PortalKind::Passage => "durchgang",
            PortalKind::Sidewalk => "gehweg",
            PortalKind::Stairs => "treppe",
            PortalKind::Tram { .. } => "tram",
        };
        let pts: Vec<String> = p
            .points
            .iter()
            .map(|pt| {
                let tile = pt.tile.map_or("–".to_owned(), |t| t.0.to_string());
                let [x, y, z] = pt.point_mm;
                format!("{tile}:({}, {}, {})", meters(x), meters(y), meters(z))
            })
            .collect();
        writeln!(
            out,
            "{:<9} {} ↔ {}: {}",
            kind,
            key(p.a),
            key(p.b),
            pts.join(" ")
        )
        .unwrap();
    }
    insta::assert_snapshot!("mini_nav_input", out);
}
