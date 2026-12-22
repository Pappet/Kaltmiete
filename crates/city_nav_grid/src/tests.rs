//! Tests des Backends über die öffentliche Schnittstelle, mit kleinen,
//! im Code gebauten Kacheln (Tür, Treppenhaus). Die Zahlen stammen aus dem
//! Modell des Plans (`stairwell.py`, `checks.py`).

use super::*;
use crate::raster::tests::{push_quad, push_rect};
use city_nav::Vec3;

pub(crate) fn view(mesh: &NavMeshData) -> GridView {
    GridView::decode(mesh).unwrap()
}

pub(crate) fn build(input: &NavBuildInput) -> NavMeshData {
    GridBackend.build(input, &NavSettings::default()).unwrap()
}

/// Mesh mit Standard-Einstellungen, aber Radius `radius` (m).
pub(crate) fn mesh_with(input: &NavBuildInput, radius: f32) -> NavMeshData {
    let s = NavSettings {
        agent_radius: radius,
        ..NavSettings::default()
    };
    GridBackend.build(input, &s).unwrap()
}

/// Wie [`mesh_with`], dekodiert; `None`, wenn der Bau fehlschlägt.
pub(crate) fn try_view_with(input: &NavBuildInput, radius: f32) -> Option<GridView> {
    let s = NavSettings {
        agent_radius: radius,
        ..NavSettings::default()
    };
    GridBackend
        .build(input, &s)
        .ok()
        .map(|m| GridView::decode(&m).unwrap())
}

pub(crate) fn view_with(input: &NavBuildInput, radius: f32) -> GridView {
    try_view_with(input, radius).unwrap()
}

fn m(p: [i32; 3]) -> Vec3 {
    mm::point_to_meters(p)
}

const AGENT: AgentShape = AgentShape {
    radius: 0.3,
    height: 1.8,
};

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

/// Notiz 0036: In einer Öffnung bleiben bei R = 0,3 m und C = 0,1 m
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

/// Notiz 0036 („Grenzen“): Gang 8 Zellen (x 8,45 … 9,15), Lauf 1 6 Zellen, Lauf 2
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
    let err = backend
        .rebuild_tile(&mut mesh, TileId(7), &NavBuildInput::default())
        .unwrap_err();
    assert!(
        err.to_string().contains("TileId(7)"),
        "Kachel im Fehler: {err}"
    );
    assert_eq!(mesh.payload, before.payload);
}

/// Treppenhaus: Weg von Süd nach Nord durch den Gang neben der Treppe
/// (Haustür → Hoftür) und vom Antritt über Lauf 1, Podest und Lauf 2 bis
/// zum Übergabepunkt 0,6 m vor der Lochkante (e + 2 636).
#[test]
fn stairwell_paths() {
    let mesh = build(&stairwell());
    let v = view(&mesh);
    let path = GridBackend
        .find_path(&mesh, m([10_000, 0, -500]), m([10_000, 0, -11_500]), &AGENT)
        .unwrap();
    assert!(
        path.points
            .windows(2)
            .any(|w| w[0].z > -6_000.0e-3 && w[1].z < -6_000.0e-3 && w[0].x < 9.5 && w[1].x < 9.5),
        "der Weg führt durch den Gang: {:?}",
        path.points
    );
    // Antritt (Mitte Wandlauf, 0,45 m vor der Treppe) → Lauf 2 oben.
    let top = [10_100, 2_636, -7_100];
    assert!(v.is_walkable_point(top));
    let path = GridBackend
        .find_path(&mesh, m([11_300, 0, -8_150]), m(top), &AGENT)
        .unwrap();
    let ys: Vec<f32> = path.points.iter().map(|p| p.y).collect();
    assert!(
        ys.iter().any(|&y| (y - 1.5).abs() < 0.01),
        "über das Podest: {ys:?}"
    );
    for w in path.points.windows(2) {
        let (a, b) = (
            mm::point_to_mm(w[0]).unwrap(),
            mm::point_to_mm(w[1]).unwrap(),
        );
        assert!(v.segment_walkable([a[0], a[2]], [b[0], b[2]]), "{w:?}");
    }
}

#[test]
fn agent_radius_and_coordinate_limits() {
    let mesh = build(&stairwell());
    let (a, b) = (m([10_000, 0, -500]), m([9_000, 0, -10_000]));
    assert!(GridBackend.find_path(&mesh, a, b, &AGENT).is_some());
    let small = AgentShape {
        radius: 0.2,
        height: 1.8,
    };
    assert!(
        GridBackend.find_path(&mesh, a, b, &small).is_some(),
        "kleiner geht"
    );
    let big = AgentShape {
        radius: 0.31,
        height: 1.8,
    };
    assert!(
        GridBackend.find_path(&mesh, a, b, &big).is_none(),
        "größer nicht"
    );
    let nan = AgentShape {
        radius: f32::NAN,
        height: 1.8,
    };
    assert!(GridBackend.find_path(&mesh, a, b, &nan).is_none());
    let negative = AgentShape {
        radius: -1.0,
        height: 1.8,
    };
    assert!(GridBackend.find_path(&mesh, a, b, &negative).is_none());
    // |mm| > MAX_COORD_MM bzw. nicht endlich → None; die Grenze selbst geht.
    let far = Vec3::new(16_384.002, 0.0, -0.5);
    assert!(GridBackend.find_path(&mesh, far, b, &AGENT).is_none());
    assert!(GridBackend.nearest_walkable(&mesh, far).is_none());
    let nan = Vec3::new(f32::NAN, 0.0, -0.5);
    assert!(GridBackend.nearest_walkable(&mesh, nan).is_none());
    let edge = Vec3::new(16_384.0, 0.0, -0.5);
    assert!(GridBackend.nearest_walkable(&mesh, edge).is_some());
    // Fremdes Mesh → None.
    let foreign = NavMeshData {
        backend: "recast".into(),
        ..mesh.clone()
    };
    assert!(GridBackend.find_path(&foreign, a, b, &AGENT).is_none());
    assert!(GridBackend.nearest_walkable(&foreign, a).is_none());
    // Endpunkt in der Treppe, aber auf Bodenhöhe: falsche Höhe → None.
    assert!(
        GridBackend
            .find_path(&mesh, a, m([10_100, 0, -7_100]), &AGENT)
            .is_none()
    );
}

#[test]
fn nearest_walkable_returns_the_point_itself() {
    let mesh = build(&stairwell());
    let p = m([9_000, 120, -2_000]);
    let q = GridBackend.nearest_walkable(&mesh, p).unwrap();
    assert_eq!((q.x, q.y, q.z), (p.x, 0.0, p.z));
}
