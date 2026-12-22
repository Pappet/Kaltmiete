//! Abnahme 6 (Issue #117, Plan §11): Bau aller Kacheln von `mini` im Release
//! unter 50 ms. Gemessen wird nur `GridBackend::build` über die vorbereiteten
//! Eingaben; `graybox::build`, `furnish` und `nav_input` sind Importschritte.
//! Im Debug-Build ignoriert; CI startet den Test mit `--release`.

use city_content::Registry;
use city_graybox::Furnishing;
use city_nav::{NavBackend, NavBuildInput, NavSettings};
use city_nav_grid::{CellState, GridBackend, GridView};
use std::path::Path;
use std::time::{Duration, Instant};

const RUNS: usize = 5;
const LIMIT: Duration = Duration::from_millis(50);

fn inputs(with_furniture: bool) -> Vec<(String, NavBuildInput)> {
    let reg = Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content muss laden");
    let def = reg.district("mini").unwrap();
    let layout = reg.district_layout("mini").unwrap();
    let (gb, furn) = city_graybox::furnish_registry(&reg, "mini").unwrap();
    let furn = if with_furniture {
        furn
    } else {
        Furnishing::default()
    };
    city_graybox::nav_input(def, layout, &gb, &furn)
        .tiles
        .into_iter()
        .map(|t| (t.key, t.input))
        .collect()
}

/// Kennzahlen aller Kacheln.
#[derive(Default)]
struct Stats {
    cells: usize,
    covered: usize,
    walkable: usize,
    bytes: usize,
    /// Größte Kachel: Schlüssel, Zellen, payload-Bytes.
    largest: (String, usize, usize),
}

fn stats(tiles: &[(String, NavBuildInput)]) -> Stats {
    let settings = NavSettings::default();
    let mut s = Stats::default();
    for (key, input) in tiles {
        let mesh = GridBackend.build(input, &settings).unwrap();
        let view = GridView::decode(&mesh).unwrap();
        let n = view.len();
        s.cells += n;
        s.covered += (0..n)
            .filter(|&i| view.state(i) != CellState::Empty)
            .count();
        s.walkable += (0..n)
            .filter(|&i| view.state(i) == CellState::Walkable)
            .count();
        s.bytes += mesh.payload.len();
        if n > s.largest.1 {
            s.largest = (key.clone(), n, mesh.payload.len());
        }
    }
    s
}

impl std::fmt::Display for Stats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (key, n, b) = &self.largest;
        write!(
            f,
            "{} Zellen ({} bedeckt, {} begehbar), payload {} B, größte {key} {n} Zellen {b} B",
            self.cells, self.covered, self.walkable, self.bytes
        )
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release messen")]
fn build_all_tiles_of_mini_under_50_ms() {
    let tiles = inputs(true);
    let settings = NavSettings::default();
    let mut best = Duration::MAX;
    let mut largest_mesh = None;
    for _ in 0..RUNS {
        let start = Instant::now();
        let meshes: Vec<_> = tiles
            .iter()
            .map(|(_, input)| GridBackend.build(input, &settings).unwrap())
            .collect();
        best = best.min(start.elapsed());
        largest_mesh = meshes.into_iter().max_by_key(|m| m.payload.len());
    }
    let mesh = largest_mesh.unwrap();
    let mut decode = Duration::MAX;
    for _ in 0..RUNS {
        let start = Instant::now();
        let view = GridView::decode(&mesh).unwrap();
        decode = decode.min(start.elapsed());
        assert!(!view.is_empty());
    }
    println!(
        "mini: {} Kacheln, Bau {:.2} ms (min. aus {RUNS}), Dekodieren der größten {:.3} ms",
        tiles.len(),
        best.as_secs_f64() * 1e3,
        decode.as_secs_f64() * 1e3
    );
    println!("mit Möbeln: {}", stats(&tiles));
    println!("ohne Möbel: {}", stats(&inputs(false)));
    assert!(best < LIMIT, "Bau aller Kacheln dauerte {best:?}");
}
