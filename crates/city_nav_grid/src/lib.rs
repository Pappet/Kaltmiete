//! Raster-Navigation je Ort hinter [`NavBackend`] (Aufgabe 3.2, Issue #117,
//! Notiz 0036).
//!
//! - **Eine [`NavMeshData`] ist genau eine Kachel** (ein Ort). `build` kennt
//!   keine `TileId`, `find_path` keine Kachel; die Zuordnung
//!   `TileId → NavMeshData` hält der Aufrufer (ab 3.4 eine `BTreeMap`).
//!   Deshalb speichert das `payload` die Einstellungen in mm, und
//!   [`NavBackend::rebuild_tile`] baut mit ihnen bitgleich neu.
//! - **Rastern in ganzen mm:** Zelle `cell_size` (0,1 m) global ausgerichtet
//!   (`div_euclid`), Abdeckung „Zellmitte im geschlossenen Dreieck“, eine
//!   Höhe je Zelle, die höchste Fläche gewinnt. Koordinaten von Eingabe und
//!   Abfragen sind auf `|mm| ≤` [`MAX_COORD_MM`] begrenzt.
//! - **Hindernisse und Erosion:** leere Zellen und die höhere Zelle einer
//!   Stufe über `max_step`; Erosion mit einer Scheibe vom Radius
//!   `agent_radius`.
//! - **Wegesuche:** A* über 8 Nachbarn (Kosten 10/14, oktile Heuristik, keine
//!   Ecken schneiden, Tie-Break `(f, h, Zellindex)`), Glättung von vorne nach
//!   hinten über eine ganzzahlige Supercover-Sichtlinie mit Stufen- und
//!   Höhenprüfung ([`SMOOTH_HEIGHT_TOL_MM`]).
//! - **`nearest_walkable`:** Ringsuche nach dem 3D-Abstand in mm².
//!
//! Endpunkte von `find_path` müssen auf einer begehbaren Zelle liegen
//! (`|y − h| ≤ max_step`), sonst `None`; Standpunkte gehen vorher durch
//! `nearest_walkable`. Ergebnisse hängen nur von ganzen mm ab (Determinismus).
//!
//! Reine Rust-Logik ohne Bevy (`scripts/check-sim-deps.sh`).

mod astar;
mod erode;
mod grid;
mod mm;
mod nearest;
mod payload;
mod raster;
mod smooth;

pub use grid::{CellState, GridView};
pub use mm::GridSettings;

use city_nav::{
    AgentShape, NavBackend, NavBuildInput, NavError, NavMeshData, NavPath, NavSettings, TileId,
    Vec3,
};

/// Name des Backends in [`NavMeshData::backend`].
pub const BACKEND: &str = "grid";
/// Format-Version des `payload`.
pub const FORMAT_VERSION: u32 = 1;
/// Obergrenze der Zellen je Kachel (Schutz vor Fehleingaben; 200 × 200 m bei
/// 0,1 m).
pub const MAX_CELLS: usize = 4_000_000;
/// Größter Betrag einer Koordinate in mm (Eingabe und Abfragen): `f32` → mm
/// ist bis hierher exakt (erster Fehler bei 16 384 001 mm).
pub const MAX_COORD_MM: i32 = 16_384_000;
/// Höhentoleranz der Glättung: Jede Zelle einer übersprungenen Strecke liegt
/// höchstens so weit von der linearen Höhe zwischen den Endpunkten (halbe
/// Zelle bei 0,1 m). Kleiner als `max_step`, damit die Gerade nicht über den
/// Knick Boden → Treppenlauf springt (Notiz 0036).
pub const SMOOTH_HEIGHT_TOL_MM: i32 = 50;
/// Orthogonale Schrittkosten.
pub const COST_STRAIGHT: u32 = 10;
/// Diagonale Schrittkosten.
pub const COST_DIAGONAL: u32 = 14;

/// Raster-Backend. Zustandslos; jede Kachel steckt in ihrer [`NavMeshData`].
#[derive(Clone, Copy, Debug, Default)]
pub struct GridBackend;

/// Baut eine Kachel mit Einstellungen in mm (`build` und `rebuild_tile`).
fn build_mm(input: &NavBuildInput, s: GridSettings) -> Result<NavMeshData, NavError> {
    s.check()?;
    let field = raster::rasterize(input, &s)?;
    let state = erode::classify(&field, s.cell_mm, s.agent_radius_mm, s.max_step_mm);
    payload::encode(&payload::Decoded {
        settings: s,
        origin: field.origin,
        size: field.size,
        state,
        height: field.height,
    })
}

impl NavBackend for GridBackend {
    fn build(
        &self,
        input: &NavBuildInput,
        settings: &NavSettings,
    ) -> Result<NavMeshData, NavError> {
        build_mm(input, GridSettings::from_nav(settings)?)
    }

    /// Ersetzt den ganzen Inhalt von `mesh` durch einen Neubau mit den dort
    /// gespeicherten Einstellungen; bitgleich mit `build(input, settings)`.
    /// `tile` erscheint nur in Fehlermeldungen. Ist `mesh` kein Raster-Mesh
    /// der Version 1 oder schlägt der Bau fehl, bleibt `mesh` unverändert.
    fn rebuild_tile(
        &self,
        mesh: &mut NavMeshData,
        tile: TileId,
        input: &NavBuildInput,
    ) -> Result<(), NavError> {
        let settings = payload::decode(mesh)
            .map_err(|e| NavError::Build(format!("Kachel {tile:?}: {e}")))?
            .settings;
        let fresh = build_mm(input, settings)
            .map_err(|e| NavError::Build(format!("Kachel {tile:?}: {e}")))?;
        *mesh = fresh;
        Ok(())
    }

    /// Weg innerhalb der Kachel. `None`, wenn ein Endpunkt nicht auf einer
    /// begehbaren Zelle liegt (`|y − h| ≤ max_step`), nicht endlich ist oder
    /// über [`MAX_COORD_MM`] liegt, wenn `agent.radius` negativ oder größer
    /// als der Bau-Radius ist (das Raster ist für diesen erodiert) oder wenn es keine
    /// Verbindung gibt. `agent.height` prüft Version 1 nicht (einlagige
    /// Kacheln, unter den Treppenläufen ist nichts begehbar). Punkte in
    /// Metern, `y` = Zellhöhe.
    fn find_path(
        &self,
        mesh: &NavMeshData,
        from: Vec3,
        to: Vec3,
        agent: &AgentShape,
    ) -> Option<NavPath> {
        let v = GridView::decode(mesh).ok()?;
        let radius = mm::meters_to_mm(agent.radius)?;
        if radius < 0 || radius > v.settings().agent_radius_mm {
            return None;
        }
        let points = smooth::find_path_mm(&v, mm::point_to_mm(from)?, mm::point_to_mm(to)?)?;
        Some(NavPath {
            points: points.into_iter().map(mm::point_to_meters).collect(),
        })
    }

    /// Nächster begehbarer Punkt: der Punkt selbst auf Zellhöhe, wenn er
    /// begehbar ist, sonst die nächste begehbare Zellmitte nach dem
    /// 3D-Abstand (Tie-Break Zellindex). `None` ohne begehbare Zelle oder bei
    /// einem ungültigen Punkt.
    fn nearest_walkable(&self, mesh: &NavMeshData, point: Vec3) -> Option<Vec3> {
        let v = GridView::decode(mesh).ok()?;
        nearest::nearest_mm(&v, mm::point_to_mm(point)?).map(mm::point_to_meters)
    }
}

#[cfg(test)]
mod tests;
