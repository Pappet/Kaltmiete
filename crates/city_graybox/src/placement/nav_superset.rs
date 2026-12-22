//! Invariante Regel 5 ⇒ Navigation (Plan 3.2 §10, Notiz 0036): Jede Zelle,
//! die im Raster von Regel 5 ([`WalkGrid`]) begehbar ist, ist auch im
//! Nav-Raster (`city_nav_grid`) begehbar, und jede 4er-Kante zwischen zwei
//! solchen Zellen ist dort ein erlaubter Schritt. Meldet der Validator keine
//! Befunde, findet `find_path` diese Wege also für beliebige Möbelmaße
//! (außerhalb der Treppengrundflächen).
//!
//! Voraussetzungen: Radius ein Vielfaches der Zelle, Innenflächen auf dem
//! Zellraster; dann haben beide Raster dieselben Zellmitten, und das Quadrat
//! ±R von Regel 5 ist strenger als die Scheibe der Erosion. Die Nav-Seite
//! nimmt dieselbe Schnitt- und Dreieckfunktion wie `nav_input`.
//!
//! Kindmodul von `placement`, weil `WalkGrid`, `Room` und `walk_grid` privat
//! sind; `city_nav_grid` ist nur Dev-Abhängigkeit dieser Crate.

use super::*;
use crate::nav::{floor_pieces, nav_input, push_rect};
use city_nav::{NavBackend, NavBuildInput};
use city_nav_grid::{CellState, GridBackend, GridView};
use proptest::prelude::*;
use std::path::Path;

/// Prüft die Invariante für ein Raster; Zellmitten in `skip` (geschlossen)
/// zählen nicht. Gibt die Zahl der geprüften Zellen zurück.
fn check(
    grid: &WalkGrid,
    view: &GridView,
    skip: &[PlanRect],
    label: &str,
) -> Result<usize, String> {
    let step = i64::from(view.settings().max_step_mm);
    // `None`: Zellmitte in `skip`; sonst die begehbare Nav-Zelle, falls es sie gibt.
    let nav_cell = |i: i32, j: i32| -> Option<Option<usize>> {
        let (cx, cy) = grid.center(i, j);
        if skip.iter().any(|r| r.contains_point(cx, cy)) {
            return None;
        }
        Some(
            view.cell_at(cx, cy)
                .filter(|&c| view.state(c) == CellState::Walkable),
        )
    };
    let mut checked = 0;
    for j in 0..grid.ny {
        for i in 0..grid.nx {
            if !grid.walk[(j * grid.nx + i) as usize] {
                continue;
            }
            let Some(cell) = nav_cell(i, j) else {
                continue;
            };
            let Some(c) = cell else {
                return Err(format!(
                    "{label}: Zelle {:?} in Regel 5 begehbar, im Nav-Raster nicht",
                    grid.center(i, j)
                ));
            };
            checked += 1;
            for (ni, nj) in [(i + 1, j), (i, j + 1)] {
                if ni >= grid.nx || nj >= grid.ny || !grid.walk[(nj * grid.nx + ni) as usize] {
                    continue;
                }
                let Some(other) = nav_cell(ni, nj) else {
                    continue;
                };
                let ok = other.is_some_and(|d| {
                    let (hc, hd) = (
                        view.height_mm(c).unwrap_or(0),
                        view.height_mm(d).unwrap_or(0),
                    );
                    (i64::from(hc) - i64::from(hd)).abs() <= step
                });
                if !ok {
                    return Err(format!(
                        "{label}: Kante {:?} → {:?} in Regel 5 begehbar, im Nav-Raster kein Schritt",
                        grid.center(i, j),
                        grid.center(ni, nj)
                    ));
                }
            }
        }
    }
    Ok(checked)
}

fn build_view(input: &NavBuildInput) -> GridView {
    let mesh = GridBackend
        .build(input, &NavSettings::default())
        .expect("Kachel muss bauen");
    GridView::decode(&mesh).unwrap()
}

/// `mini` mit Möbeln: je Ort das Raster genau wie in der Prüfung
/// (Treppensperren und Grundflächen ohne Rückfall-Posen), daneben die Kachel
/// aus `nav_input`.
#[test]
fn walk_grid_is_subset_of_nav_in_mini() {
    let reg = city_content::Registry::load_dir(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"),
    )
    .expect("Content muss laden");
    let def = reg.district("mini").unwrap();
    let layout = reg.district_layout("mini").unwrap();
    let gb = crate::build(def, layout);
    let furn = furnish(def, layout, &reg.objects, &gb);
    assert!(furn.findings.is_empty(), "{:?}", furn.findings);
    let input = nav_input(def, layout, &gb, &furn);
    let (all, _) = spaces(def, layout);
    let mut total = 0;
    for space in &all {
        let room = Room::new(space, &all, def, &gb);
        let items: Vec<Item> = furn
            .placements
            .iter()
            .filter(|p| p.place == space.place && p.source != PoseSource::Fallback)
            .map(|p| Item {
                key: p.object.clone(),
                footprint: p.footprint,
                slots: p.slots.clone(),
            })
            .collect();
        let refs: Vec<&Item> = items.iter().collect();
        let grid = walk_grid(&room, &refs);
        let view = build_view(&input.tile(space.place).expect("Kachel fehlt").input);
        let skip: Vec<PlanRect> = gb
            .stairs
            .iter()
            .filter(|st| st.lower == space.place || st.upper == space.place)
            .map(|st| st.footprint)
            .collect();
        total += check(&grid, &view, &skip, &space.key).unwrap_or_else(|e| panic!("{e}"));
    }
    // Gemessen 269 771 Zellen (Stand #138); die Schranke fängt einen
    // Test ab, der still fast nichts prüft.
    assert!(total > 250_000, "nur {total} Zellen geprüft");
}

/// Koordinate in mm, zur Hälfte genau auf einer Zellmitte (…50) oder
/// Zellgrenze (…00).
fn coord(lo: i32, hi: i32) -> impl Strategy<Value = i32> {
    prop_oneof![lo..hi, (lo / 50..hi / 50).prop_map(|v| v * 50)]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]
    /// Zufallsräume mit Möbeln in beliebigen mm.
    #[test]
    fn walk_grid_is_subset_of_nav_random(
        x0 in -30_i32..30,
        y0 in -30_i32..30,
        w in 5_i32..60,
        d in 5_i32..60,
        boxes in prop::collection::vec((coord(-3_000, 9_000), coord(-3_000, 9_000), 1_i32..2_500, 1_i32..2_500), 0..8),
    ) {
        let inner = PlanRect::new(x0 * 100, y0 * 100, (x0 + w) * 100, (y0 + d) * 100);
        let mut grid = WalkGrid::new(&inner);
        let rects: Vec<PlanRect> = boxes.iter().map(|&(x, y, a, b)| PlanRect::new(x, y, x + a, y + b)).collect();
        for r in &rects {
            grid.block(r);
        }
        let mut input = NavBuildInput::default();
        for piece in floor_pieces(&inner, &rects) {
            push_rect(&mut input, &piece, 0);
        }
        let Ok(mesh) = GridBackend.build(&input, &NavSettings::default()) else {
            // Keine Fläche übrig: dann ist auch in Regel 5 nichts begehbar.
            prop_assert!(grid.walk.iter().all(|w| !w));
            return Ok(());
        };
        let view = GridView::decode(&mesh).unwrap();
        if let Err(e) = check(&grid, &view, &[], "Zufallsraum") {
            prop_assert!(false, "{}", e);
        }
    }
}
