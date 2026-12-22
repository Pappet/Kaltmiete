//! Tests des Backends über die öffentliche Schnittstelle, mit kleinen,
//! im Code gebauten Kacheln (Tür, Treppenhaus). Die Zahlen stammen aus dem
//! Modell des Plans (`stairwell.py`, `checks.py`).

use super::*;
use crate::raster::tests::{push_quad, push_rect};

pub(crate) fn view(mesh: &NavMeshData) -> GridView {
    GridView::decode(mesh).unwrap()
}

pub(crate) fn build(input: &NavBuildInput) -> NavMeshData {
    GridBackend.build(input, &NavSettings::default()).unwrap()
}

/// Begehbare Zellmitten (x, mm) der Zeile mit der Zellmitte `z` zwischen
/// `x0` und `x1`.
pub(crate) fn band(v: &GridView, z: i32, x0: i32, x1: i32) -> Vec<i32> {
    let mut out = Vec::new();
    let mut x = x0.div_euclid(100) * 100 + 50;
    while x <= x1 {
        if let Some(c) = v.cell_at(x, z)
            && v.state(c) == CellState::Walkable
        {
            out.push(x);
        }
        x += 100;
    }
    out
}

/// Zwei Räume, getrennt durch eine Wand (z −100 … 100) mit einer Öffnung
/// `x ∈ [0, w)`.
pub(crate) fn door_tile(w: i32) -> NavBuildInput {
    let mut input = NavBuildInput::default();
    push_rect(&mut input, [-3_000, -3_000, 3_000, -100], 0);
    push_rect(&mut input, [-3_000, 100, 3_000, 3_000], 0);
    push_rect(&mut input, [0, -100, w, 100], 0);
    input
}

/// Plan §5.3: In einer Öffnung bleiben bei R = 0,3 m und C = 0,1 m
/// `w/C − 6` Zellen, in der 1,0-m-Tür also 4 (äußere Mitten 0,3 m).
#[test]
fn door_table() {
    for (w, cells) in [
        (600, 0),
        (700, 1),
        (800, 2),
        (900, 3),
        (1_000, 4),
        (1_200, 6),
    ] {
        let v = view(&build(&door_tile(w)));
        let row = band(&v, -50, 0, w);
        assert_eq!(row.len(), cells, "Öffnung {w} mm: {row:?}");
        assert_eq!(band(&v, 50, 0, w), row, "beide Zeilen der Wand");
    }
    let v = view(&build(&door_tile(1_000)));
    assert_eq!(band(&v, -50, 0, 1_000), vec![350, 450, 550, 650]);
}

/// Treppenhaus A von `mini` (`a_stairs_0`, ohne Türen): Innenfläche
/// x 8,1 … 11,9, z −11,9 … −0,1, Treppe x 9,5 … 11,9, z −7,7 … −4,3, Lauf 1
/// an der Ostwand, Lauf 2 innen, Podest auf 1,5 m; Rampen wie
/// `city_graybox::colliders::stair_ramps`.
pub(crate) fn stairwell() -> NavBuildInput {
    let mut input = NavBuildInput::default();
    // Boden ohne Treppengrundfläche.
    push_rect(&mut input, [8_100, -11_900, 11_900, -7_700], 0);
    push_rect(&mut input, [8_100, -4_300, 11_900, -100], 0);
    push_rect(&mut input, [8_100, -7_700, 9_500, -4_300], 0);
    // Lauf 1: z −7 975 (0) → −5 500 (1 500); Lauf 2: −5 225 (1 500) → −7 700 (3 000).
    push_quad(
        &mut input,
        [10_700, -7_975, 11_900, -5_500],
        [0, 1_500, 0, 1_500],
    );
    push_quad(
        &mut input,
        [9_500, -7_700, 10_700, -5_225],
        [3_000, 1_500, 3_000, 1_500],
    );
    push_rect(&mut input, [9_500, -5_500, 11_900, -4_300], 1_500);
    input
}

/// Plan §5.4: Gang 8 Zellen (x 8,45 … 9,15), Lauf 1 6 Zellen, Lauf 2
/// 4 Zellen, Podest 17 Zellen.
#[test]
fn stairwell_matches_the_model() {
    let v = view(&build(&stairwell()));
    let gang = band(&v, -5_950, 8_000, 9_600);
    assert_eq!(gang.len(), 8, "{gang:?}");
    assert_eq!((gang[0], gang[7]), (8_450, 9_150));
    let run1 = band(&v, -6_650, 10_600, 12_000);
    assert_eq!(run1, vec![11_050, 11_150, 11_250, 11_350, 11_450, 11_550]);
    let run2 = band(&v, -6_650, 9_400, 10_800);
    assert_eq!(run2, vec![9_950, 10_050, 10_150, 10_250]);
    let landing = band(&v, -4_950, 9_400, 12_000);
    assert_eq!(landing.len(), 17, "{landing:?}");
    assert_eq!((landing[0], landing[16]), (9_950, 11_550));
    // Höhen: Lauf 2 am Rand ist Hindernis (Stufe zum Gang bzw. zu Lauf 1).
    let edge = v.cell_at(9_550, -6_650).unwrap();
    assert_eq!(v.state(edge), CellState::Blocked);
    let top = v.cell_at(10_150, -7_650).unwrap();
    assert_eq!(v.height_mm(top), Some(2_970));
}

#[test]
fn build_is_bitwise_deterministic() {
    let a = build(&stairwell());
    let b = build(&stairwell());
    assert_eq!(a.payload, b.payload);
    assert_eq!((a.version, a.backend.as_str()), (FORMAT_VERSION, BACKEND));
    let v = view(&a);
    assert_eq!(
        v.settings(),
        GridSettings::from_nav(&NavSettings::default()).unwrap()
    );
}

#[test]
fn rebuild_tile_uses_the_stored_settings() {
    let other = NavSettings {
        agent_radius: 0.2,
        ..NavSettings::default()
    };
    let backend = GridBackend;
    let mut mesh = backend.build(&door_tile(1_000), &other).unwrap();
    backend
        .rebuild_tile(&mut mesh, TileId(7), &stairwell())
        .unwrap();
    assert_eq!(
        mesh.payload,
        backend.build(&stairwell(), &other).unwrap().payload
    );
    assert_ne!(mesh.payload, build(&stairwell()).payload);

    // Fehler: fremdes Backend, falsche Version, ungültige Eingabe → `Err`,
    // das Mesh bleibt unverändert.
    let before = mesh.clone();
    let mut foreign = NavMeshData {
        backend: "recast".into(),
        ..mesh.clone()
    };
    let err = backend
        .rebuild_tile(&mut foreign, TileId(7), &stairwell())
        .unwrap_err();
    assert!(err.to_string().contains("TileId(7)"), "{err}");
    assert_eq!(foreign.backend, "recast");
    assert_eq!(foreign.payload, before.payload);
    let mut old = NavMeshData {
        version: 0,
        ..mesh.clone()
    };
    assert!(
        backend
            .rebuild_tile(&mut old, TileId(7), &stairwell())
            .is_err()
    );
    assert_eq!(old.payload, before.payload);
    assert!(
        backend
            .rebuild_tile(&mut mesh, TileId(7), &NavBuildInput::default())
            .is_err()
    );
    assert_eq!(mesh.payload, before.payload);
}
