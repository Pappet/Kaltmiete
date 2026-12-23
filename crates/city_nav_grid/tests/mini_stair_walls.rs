//! Das Netz auf `mini` hält Abstand zu den Wänden um die Treppen (Notizen 0033
//! und 0036). Wege laufen nur über begehbare Zellen, also gilt der Abstand für
//! jeden Weg.

use city_content::Registry;
use city_graybox::{BoxKind, GrayBox};
use city_nav::{EdgeKind, NavBackend, NavSettings};
use city_nav_grid::{CellState, GridBackend, GridView};
use std::path::Path;

/// Kleinster Abstand irgendeines Punkts einer begehbaren Zelle zur Wand. Weil
/// die Wände auf dem Raster liegen, bleiben vom Radius 0,3 m auch an der Ecke
/// am Ende der mittleren Wand 0,28 m.
const MIN_GAP_MM: f64 = 250.0;
/// Abstand der Bahn auf dem festen Stück am Kopf der Treppe: die Mitte zwischen
/// zwei Wänden mit 1,0 m Abstand.
const LANE_GAP_MM: f64 = 500.0;
/// Höhe eines Bewohners über seinem Fußpunkt, samt Rand (mm).
const BODY_MM: i32 = 1_800;

/// Abstand zweier Intervalle; 0, wenn sie sich berühren.
fn gap(a: (i32, i32), b: (i32, i32)) -> f64 {
    f64::from((b.0 - a.1).max(a.0 - b.1).max(0))
}

/// Abstand eines Rechtecks `[x0, x1] × [z0, z1]` von einer Wand im Grundriss,
/// wenn ein Körper auf Höhe `y` sie treffen könnte.
fn wall_gap(w: &GrayBox, x: (i32, i32), z: (i32, i32), y: i32) -> Option<f64> {
    let [lo, hi] = [w.min_mm, w.max_mm];
    (lo[1] < y + BODY_MM && y < hi[1]).then(|| gap(x, (lo[0], hi[0])).hypot(gap(z, (lo[2], hi[2]))))
}

#[test]
fn net_keeps_off_the_stair_walls() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let reg = Registry::load_dir(dir).expect("Content muss laden");
    let def = reg.district("mini").unwrap();
    let layout = reg.district_layout("mini").unwrap();
    let (gb, furn) = city_graybox::furnish_registry(&reg, "mini").unwrap();
    let input = city_graybox::nav_input(def, layout, &gb, &furn);
    let half = (NavSettings::default().cell_size * 500.0).round() as i32;
    for st in &gb.stairs {
        let walls: Vec<&GrayBox> = gb
            .boxes
            .iter()
            .filter(|b| b.kind == BoxKind::StairWall && st.footprint.contains_rect(&b.plan()))
            .filter(|b| b.building == st.building)
            .collect();
        assert!(walls.len() >= 7, "{}", walls.len());
        let nearest = |x: (i32, i32), z: (i32, i32), y: i32| {
            let gaps = walls.iter().filter_map(|w| wall_gap(w, x, z, y));
            gaps.fold(f64::MAX, f64::min)
        };
        let (mut closest, mut on_stair) = (f64::MAX, 0);
        for place in [st.lower, st.upper] {
            let tile = input.tile(place).unwrap();
            let mesh = GridBackend.build(&tile.input, &NavSettings::default());
            let view = GridView::decode(&mesh.unwrap()).unwrap();
            for i in (0..view.len()).filter(|&i| view.state(i) == CellState::Walkable) {
                let [x, z] = view.center_mm(i);
                let y = view.height_mm(i).unwrap();
                let d = nearest((x - half, x + half), (z - half, z + half), y);
                assert!(
                    d >= MIN_GAP_MM,
                    "{}: Zelle ({x}, {y}, {z}) nur {d:.0} mm neben einer Treppenwand",
                    tile.key
                );
                closest = closest.min(d);
                on_stair += usize::from(st.footprint.contains_point(x, z));
            }
        }
        assert!(on_stair > 100, "{on_stair}");
        println!(
            "{} → {}: {on_stair} Zellen auf der Treppe, kleinster Abstand {closest:.0} mm",
            st.lower_key, st.upper_key
        );
        // Das feste Stück: Lauf 2 oben, Lochkante, Austritt.
        let portal = input.portals.iter().find(|p| p.portal == st.portal);
        let points = &portal.unwrap().points;
        assert_eq!(portal.unwrap().kind, EdgeKind::Stairs);
        for pair in points[1..].windows(2) {
            let (a, b) = (pair[0].point_mm, pair[1].point_mm);
            for t in 0..=20 {
                let [x, y, z] = [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t / 20);
                let d = nearest((x, x), (z, z), y);
                assert!(d >= LANE_GAP_MM, "({x}, {y}, {z}): {d:.0} mm");
            }
        }
    }
}
