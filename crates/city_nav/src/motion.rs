//! Standpunkte und Kantenwege (Entwurf M3 §1.4, Aufgabe 3.3).
//!
//! Reine Geometrie auf Rechtecken im Grundriss und Punkten in
//! [`Vec3`] (Welt: `x` → `+X`, Grundriss-`y` → `+Z`, Höhe
//! `floor × FLOOR_HEIGHT_METERS` → `+Y`; Notiz 0033). Ohne `DistrictDef`,
//! damit dieselben Formeln in der Darstellung (`city_scene`) und ab 3.5 beim
//! Aufstufen in der Simulation gelten.
//!
//! - **Standpunkt** [`standpoint`]: je (Agent, Ort) ein fester Punkt nahe dem
//!   Mittelpunkt des Rechtecks, unabhängig davon, wer sonst im Raum ist, und
//!   nie auf einer gesperrten Fläche ([`PlaceArea::blocked`], Treppen).
//! - **Kantenweg** [`leg_polyline`]: Standpunkt → Portalpunkt → Standpunkt.
//!   Das ist bis auf den Versatz die Strecke, nach der die Kante bezahlt wird
//!   (Mittelpunkt → Portal → Mittelpunkt, [`portal_distance_m`]).
//! - **Portal je Ortspaar** [`cheapest_portal`]: Eine Kante des Ortsgraphen
//!   trägt kein Portal; gewählt wird das mit den kleinsten Kosten
//!   ([`portal_cost_ticks`]), bei Gleichstand der kleinste Index.
//! - **Ort eines Punkts** [`place_at`]: in ganzen mm, für Fokuspunkte.
//!
//! Keine Winkelfunktionen: Die Blickrichtung kommt als Richtungsvektor
//! ([`LegPoint::direction`]); den Winkel rechnet erst die Darstellung (R16).

use crate::backend::Vec3;
use crate::graph::{
    EdgeKind, FLOOR_HEIGHT_METERS, stairs_cost_ticks, stairs_path_meters, walk_cost_ticks,
};
pub use city_core::hash::splitmix64;
use city_core::{AgentId, PlaceId};

/// Größter Versatz des Standpunkts vom Mittelpunkt je Achse.
pub const STANDPOINT_MAX_OFFSET_M: f32 = 1.5;

/// Raster des Versatzes.
pub const STANDPOINT_STEP_M: f32 = 0.25;

/// Mindestabstand des Standpunkts vom Rand des Rechtecks: Kapselradius 0,3 m
/// plus halbe Wanddicke 0,1 m, aufgerundet auf das Raster.
pub const STANDPOINT_MARGIN_M: f32 = 0.5;

/// Mindestabstand des Standpunkts von einer gesperrten Fläche
/// ([`PlaceArea::blocked`]): der Kapselradius.
pub const STANDPOINT_CLEARANCE_M: f32 = 0.3;

/// Höhe der Bodenoberkante eines Stockwerks in Metern.
pub fn floor_y(floor: i8) -> f32 {
    (f64::from(floor) * FLOOR_HEIGHT_METERS) as f32
}

/// Grundriss eines Orts in mm für [`place_at`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaceBox {
    pub place: PlaceId,
    /// Höhe der Bodenoberkante.
    pub floor_mm: i32,
    /// `[min_x, min_z, max_x, max_z]`.
    pub rect_mm: [i32; 4],
}

/// So weit unter dem Boden zählt ein Punkt schon zum Stockwerk: Zellen des
/// Netzes liegen an Kanten bis zu 85 mm unter dem Boden. Das Stockwerk darunter
/// endet dort, wo dieses beginnt; ein Auge auf der Treppe ist deshalb immer in
/// einem Ort.
pub const PLACE_BELOW_MM: i32 = 100;

/// Ort, in dessen Grundriss und Stockwerk `pos_mm` liegt; bei mehreren der mit
/// der kleinsten `PlaceId`. Die Grenzen sind halboffen, ein Punkt auf der Kante
/// zweier Räume gehört zu genau einem. `None` heißt draußen, auf Gelände
/// ohne Ort oder über den Häusern.
///
/// Die eine Regel dafür in Simulation und Ansicht. Für einen Punkt in
/// Augenhöhe stimmt das Gebäude, das Stockwerk auf der Treppe schon vor dem
/// Fuß.
pub fn place_at(pos_mm: [i32; 3], places: impl IntoIterator<Item = PlaceBox>) -> Option<PlaceId> {
    let [x, y, z] = pos_mm.map(i64::from);
    let storey = (FLOOR_HEIGHT_METERS * 1000.0) as i64;
    places
        .into_iter()
        .filter(|p| {
            let [x0, z0, x1, z1] = p.rect_mm.map(i64::from);
            let bottom = i64::from(p.floor_mm) - i64::from(PLACE_BELOW_MM);
            (x0..x1).contains(&x) && (z0..z1).contains(&z) && (bottom..bottom + storey).contains(&y)
        })
        .map(|p| p.place)
        .min()
}

/// Rechteck eines Orts im Grundriss (Meter; `x` nach Osten, `z` nach Süden)
/// mit seinem Stockwerk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaceRect {
    pub min_x: f32,
    pub min_z: f32,
    pub max_x: f32,
    pub max_z: f32,
    pub floor: i8,
}

impl PlaceRect {
    pub const fn new(min_x: f32, min_z: f32, max_x: f32, max_z: f32, floor: i8) -> Self {
        Self {
            min_x,
            min_z,
            max_x,
            max_z,
            floor,
        }
    }

    /// Mittelpunkt im Grundriss, in `f64` wie `GridRect::center_meters`.
    pub fn center_plan(&self) -> (f64, f64) {
        (
            (f64::from(self.min_x) + f64::from(self.max_x)) * 0.5,
            (f64::from(self.min_z) + f64::from(self.max_z)) * 0.5,
        )
    }

    /// Mittelpunkt auf der Bodenoberkante.
    pub fn center(&self) -> Vec3 {
        let (x, z) = self.center_plan();
        Vec3::new(x as f32, floor_y(self.floor), z as f32)
    }

    /// Liegt `p` im Grundriss im Rechteck (Rand eingeschlossen, mit
    /// Toleranz `tol` in Metern)? Die Höhe wird nicht geprüft.
    pub fn contains_plan(&self, p: Vec3, tol: f32) -> bool {
        p.x >= self.min_x - tol
            && p.x <= self.max_x + tol
            && p.z >= self.min_z - tol
            && p.z <= self.max_z + tol
    }
}

/// Ein Ort für [`standpoint`] und [`leg_polyline`]: Rechteck und die
/// Flächen darin, auf denen niemand steht.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaceArea<'a> {
    pub place: PlaceId,
    pub rect: &'a PlaceRect,
    /// Grundflächen, auf denen kein Standpunkt liegen darf (Treppenläufe
    /// und Treppenlöcher im Boden); ihr Stockwerk zählt nicht. Leer für die
    /// meisten Orte.
    pub blocked: &'a [PlaceRect],
}

impl<'a> PlaceArea<'a> {
    /// Ort ohne gesperrte Flächen.
    pub const fn open(place: PlaceId, rect: &'a PlaceRect) -> Self {
        Self {
            place,
            rect,
            blocked: &[],
        }
    }
}

/// Halbe Zahl der Rasterschritte für eine Achse mit halber Ausdehnung
/// `half`: höchstens [`STANDPOINT_MAX_OFFSET_M`] vom Mittelpunkt (ohne
/// Grenze mit `limit = None`) und mindestens [`STANDPOINT_MARGIN_M`] vom
/// Rand.
fn axis_steps(half: f64, limit: Option<f32>) -> i64 {
    let mut room = half - f64::from(STANDPOINT_MARGIN_M);
    if let Some(limit) = limit {
        room = room.min(f64::from(limit));
    }
    (room.max(0.0) / f64::from(STANDPOINT_STEP_M)).floor() as i64
}

/// Rasterschritt `k` in `[-n, n]` aus 32 Bit, gleichverteilt.
fn axis_pick(bits: u32, n: i64) -> i64 {
    i64::from(bits) % (2 * n + 1) - n
}

/// Liegt `(x, z)` frei, also mehr als [`STANDPOINT_CLEARANCE_M`] von jeder
/// gesperrten Fläche entfernt (je Achse, wie ein Quadrat um die Kapsel)?
fn is_free(x: f64, z: f64, blocked: &[PlaceRect]) -> bool {
    let c = f64::from(STANDPOINT_CLEARANCE_M);
    blocked.iter().all(|b| {
        x <= f64::from(b.min_x) - c
            || x >= f64::from(b.max_x) + c
            || z <= f64::from(b.min_z) - c
            || z >= f64::from(b.max_z) + c
    })
}

/// Fester Standpunkt `p(agent, place)` im Rechteck auf der Bodenoberkante:
/// Mittelpunkt plus ein Versatz von höchstens 1,5 m je Achse, auf 0,25 m
/// gerastert, aus SplitMix64 über `(AgentId, PlaceId)`. Er hängt nicht davon
/// ab, wer sonst im Raum ist.
///
/// Gesperrte Flächen ([`PlaceArea::blocked`]): Liegt der Rasterpunkt aus dem
/// Hash zu nah an einer, fällt die Wahl gleichverteilt (zweiter
/// SplitMix64-Schritt) auf einen freien Rasterpunkt im selben Feld von
/// ±1,5 m. Ist dort keiner frei, nimmt er den freien Rasterpunkt im ganzen
/// Rechteck, der dem Mittelpunkt am nächsten liegt (Gleichstand: kleineres
/// `z`, dann kleineres `x`); gibt es keinen, den Mittelpunkt. Ohne gesperrte
/// Fläche ist das Ergebnis dasselbe wie ohne diese Regel.
pub fn standpoint(agent: AgentId, area: PlaceArea<'_>) -> Vec3 {
    let rect = area.rect;
    let h = splitmix64((u64::from(agent.raw()) << 32) | u64::from(area.place.raw()));
    let (cx, cz) = rect.center_plan();
    let half_x = (f64::from(rect.max_x) - f64::from(rect.min_x)) * 0.5;
    let half_z = (f64::from(rect.max_z) - f64::from(rect.min_z)) * 0.5;
    let step = f64::from(STANDPOINT_STEP_M);
    let at = |kx: i64, kz: i64| (cx + kx as f64 * step, cz + kz as f64 * step);
    let point = |kx: i64, kz: i64| {
        // Versatz in `f32` wie vor der Regel für gesperrte Flächen.
        Vec3::new(
            cx as f32 + kx as f32 * STANDPOINT_STEP_M,
            floor_y(rect.floor),
            cz as f32 + kz as f32 * STANDPOINT_STEP_M,
        )
    };
    let limit = Some(STANDPOINT_MAX_OFFSET_M);
    let (nx, nz) = (axis_steps(half_x, limit), axis_steps(half_z, limit));
    let (kx, kz) = (axis_pick(h as u32, nx), axis_pick((h >> 32) as u32, nz));
    let free = |(kx, kz): (i64, i64)| {
        let (x, z) = at(kx, kz);
        is_free(x, z, area.blocked)
    };
    if area.blocked.is_empty() || free((kx, kz)) {
        return point(kx, kz);
    }
    // Freie Rasterpunkte im Feld, Zeile für Zeile.
    let cells =
        |nx: i64, nz: i64| (-nz..=nz).flat_map(move |kz| (-nx..=nx).map(move |kx| (kx, kz)));
    let count = cells(nx, nz).filter(|&c| free(c)).count() as u64;
    if count > 0 {
        let pick = splitmix64(h) % count;
        let (kx, kz) = cells(nx, nz)
            .filter(|&c| free(c))
            .nth(pick as usize)
            .expect("pick < count");
        return point(kx, kz);
    }
    let (wx, wz) = (axis_steps(half_x, None), axis_steps(half_z, None));
    cells(wx, wz)
        .filter(|&c| free(c))
        .min_by_key(|&(kx, kz)| (kx * kx + kz * kz, kz, kx))
        .map_or_else(|| point(0, 0), |(kx, kz)| point(kx, kz))
}

/// Euklidischer Abstand über `sqrt` (korrekt gerundet), nicht `hypot`, wie
/// `city_content::district::euclid`.
fn euclid(a: (f64, f64), b: (f64, f64)) -> f64 {
    let dx = a.0 - b.0;
    let dy = a.1 - b.1;
    (dx * dx + dy * dy).sqrt()
}

/// Waagerechte Strecke Mittelpunkt `a` → Portal → Mittelpunkt `b` in Metern;
/// ohne Position die Gerade zwischen den Mittelpunkten. Dieselbe Rechnung
/// wie `horizontal_distance` in `city_content` (`district.rs`), Operation für
/// Operation, damit die Rundung auf Ticks gleich ausfällt.
pub fn portal_distance_m(a: &PlaceRect, b: &PlaceRect, position: Option<(f32, f32)>) -> f64 {
    let ca = a.center_plan();
    let cb = b.center_plan();
    match position {
        Some((px, py)) => {
            let p = (f64::from(px), f64::from(py));
            euclid(ca, p) + euclid(p, cb)
        }
        None => euclid(ca, cb),
    }
}

/// Kosten eines Portals in Ticks wie `compute_portal_cost` in `city_content`:
/// Tür, Durchgang und Gehweg über [`walk_cost_ticks`], Treppen über
/// [`stairs_cost_ticks`] über [`stairs_path_meters`] (waagerechte Strecke plus
/// Lauflänge der Treppe je Stockwerk, Issue #115). `None` für
/// Tram (Fahrzeit statt Geometrie) und für Portale, die das Stockwerk nicht
/// passend wechseln (dann gibt es auch keine Kante im Ortsgraphen).
pub fn portal_cost_ticks(
    kind: EdgeKind,
    a: &PlaceRect,
    b: &PlaceRect,
    position: Option<(f32, f32)>,
) -> Option<u64> {
    match kind {
        EdgeKind::Tram => None,
        EdgeKind::Door | EdgeKind::Passage | EdgeKind::Sidewalk => {
            (a.floor == b.floor).then(|| walk_cost_ticks(portal_distance_m(a, b, position)))
        }
        EdgeKind::Stairs => (a.floor != b.floor).then(|| {
            let horiz = portal_distance_m(a, b, position);
            stairs_cost_ticks(stairs_path_meters(horiz, a.floor.abs_diff(b.floor)))
        }),
    }
}

/// Ein Portal zwischen zwei Orten als Kandidat für [`cheapest_portal`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PortalOption {
    /// Index in `DistrictDef::portals` (Tie-Break).
    pub index: usize,
    pub kind: EdgeKind,
    /// Position im Grundriss in Metern.
    pub position: Option<(f32, f32)>,
}

/// Das Portal mit den kleinsten Kosten zwischen `a` und `b` samt Kosten; bei
/// gleichen Kosten der kleinste Index. Portale ohne Kosten (Tram, falsches
/// Stockwerk) zählen nicht.
pub fn cheapest_portal(
    a: &PlaceRect,
    b: &PlaceRect,
    options: impl IntoIterator<Item = PortalOption>,
) -> Option<(PortalOption, u64)> {
    options
        .into_iter()
        .filter_map(|o| portal_cost_ticks(o.kind, a, b, o.position).map(|c| (o, c)))
        .min_by_key(|&(o, c)| (c, o.index))
}

/// Weg einer Kante: Standpunkt im Ausgangsort → Portalpunkt → Standpunkt im
/// Zielort.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leg {
    pub kind: EdgeKind,
    /// Start, Portalpunkt, Ziel.
    pub points: [Vec3; 3],
    /// Waagerechte Länge der beiden Stücke in Metern.
    pub lengths: [f32; 2],
}

/// Ein Punkt auf einem [`Leg`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LegPoint {
    pub position: Vec3,
    /// Waagerechte Laufrichtung als Einheitsvektor (`y = 0`); Nullvektor,
    /// wenn das Stück keine waagerechte Länge hat.
    pub direction: Vec3,
    /// Stück 0 (zum Portal) oder 1 (vom Portal zum Ziel).
    pub segment: u8,
}

fn horizontal_length(a: Vec3, b: Vec3) -> f32 {
    let dx = b.x - a.x;
    let dz = b.z - a.z;
    (dx * dx + dz * dz).sqrt()
}

fn lerp(a: f32, b: f32, s: f32) -> f32 {
    a + (b - a) * s
}

/// Kantenweg von `from` nach `to` für `agent` über das Portal an `portal`
/// (Grundriss, Meter). Ohne Portalposition liegt der Portalpunkt mittig
/// zwischen den beiden Standpunkten. Bei Treppen steigt die Höhe linear über
/// den ganzen Weg; der Portalpunkt liegt auf dieser Geraden.
pub fn leg_polyline(
    agent: AgentId,
    from: PlaceArea<'_>,
    to: PlaceArea<'_>,
    kind: EdgeKind,
    portal: Option<(f32, f32)>,
) -> Leg {
    leg_between(standpoint(agent, from), standpoint(agent, to), kind, portal)
}

/// [`leg_polyline`] zwischen zwei gegebenen Punkten.
pub fn leg_between(start: Vec3, end: Vec3, kind: EdgeKind, portal: Option<(f32, f32)>) -> Leg {
    let (px, pz) = portal.unwrap_or(((start.x + end.x) * 0.5, (start.z + end.z) * 0.5));
    let mut mid = Vec3::new(px, start.y, pz);
    let lengths = [horizontal_length(start, mid), horizontal_length(mid, end)];
    if kind == EdgeKind::Stairs || start.y != end.y {
        let total = lengths[0] + lengths[1];
        let s = if total > 0.0 { lengths[0] / total } else { 0.5 };
        mid.y = lerp(start.y, end.y, s);
    }
    Leg {
        kind,
        points: [start, mid, end],
        lengths,
    }
}

/// Punkt bei Anteil `f` (0 = Start, 1 = Ziel; außerhalb wird begrenzt). Der
/// Anteil wird nach der waagerechten Länge der Stücke aufgeteilt; die Höhe
/// folgt linear dem Anteil (eben: konstant, Treppe: eine Schräge).
pub fn point_on_leg(leg: &Leg, f: f32) -> LegPoint {
    let f = if f.is_nan() { 0.0 } else { f.clamp(0.0, 1.0) };
    let [a, m, b] = leg.points;
    let total = leg.lengths[0] + leg.lengths[1];
    let y = lerp(a.y, b.y, f);
    let (segment, p0, p1, s) = if total <= 0.0 {
        (u8::from(f >= 0.5), a, b, f)
    } else {
        let along = f * total;
        if along < leg.lengths[0] || leg.lengths[1] <= 0.0 {
            let s = if leg.lengths[0] > 0.0 {
                (along / leg.lengths[0]).min(1.0)
            } else {
                1.0
            };
            (0, a, m, s)
        } else {
            let s = ((along - leg.lengths[0]) / leg.lengths[1]).clamp(0.0, 1.0);
            (1, m, b, s)
        }
    };
    let position = Vec3::new(lerp(p0.x, p1.x, s), y, lerp(p0.z, p1.z, s));
    let len = horizontal_length(p0, p1);
    let direction = if len > 0.0 {
        Vec3::new((p1.x - p0.x) / len, 0.0, (p1.z - p0.z) / len)
    } else {
        Vec3::ZERO
    };
    LegPoint {
        position,
        direction,
        segment,
    }
}

/// Anteil einer Kante zur Zeit `t` (Ticks als Kommazahl): Abfahrt
/// `d = leg_arrival − cost_ticks`, `f = clamp((t − d) / cost_ticks, 0, 1)`.
/// Bei `t ≥ leg_arrival` ist der Anteil 1.
pub fn leg_fraction(t: f64, leg_arrival: u64, cost_ticks: u64) -> f32 {
    let cost = cost_ticks.max(1);
    let depart = leg_arrival.saturating_sub(cost) as f64;
    ((t - depart) / cost as f64).clamp(0.0, 1.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::PlaceGraph;

    const AGENT: AgentId = AgentId(7);

    fn dist(a: Vec3, b: Vec3) -> f32 {
        let (dx, dy, dz) = (b.x - a.x, b.y - a.y, b.z - a.z);
        (dx * dx + dy * dy + dz * dz).sqrt()
    }

    /// Rechteck aus Rasterzellen (0,5 m) wie in `mini.ron`.
    fn grid(x: i32, y: i32, w: i32, h: i32, floor: i8) -> PlaceRect {
        let m = |c: i32| c as f32 * 0.5;
        PlaceRect::new(m(x), m(y), m(x + w), m(y + h), floor)
    }

    /// Halboffen im Grundriss, 100 mm unter dem Boden beginnt das Stockwerk,
    /// und bei Überdeckung gewinnt die kleinere `PlaceId`.
    #[test]
    fn place_at_takes_floor_and_smallest_id() {
        let room = |id, floor_mm, rect_mm| PlaceBox {
            place: PlaceId(id),
            floor_mm,
            rect_mm,
        };
        let places = [
            room(9, 0, [0, 0, 4_000, 4_000]),
            room(4, 0, [4_000, 0, 8_000, 4_000]),
            room(5, 3_000, [0, 0, 8_000, 4_000]),
            room(2, 0, [6_000, 0, 9_000, 1_000]),
        ];
        let at = |p| place_at(p, places).map(|p| p.0);
        assert_eq!(at([0, 0, 0]), Some(9));
        assert_eq!(at([3_999, 1_650, 3_999]), Some(9));
        assert_eq!(at([4_000, 0, 0]), Some(4));
        assert_eq!(at([1_000, 0, 4_000]), None);
        assert_eq!(at([-1, 0, 0]), None);
        for (y, want) in [
            (-101, None),
            (-100, Some(9)),
            (2_899, Some(9)),
            (2_900, Some(5)),
            (5_899, Some(5)),
            (5_900, None),
        ] {
            assert_eq!(at([1_000, y, 1_000]), want, "{y}");
        }
        assert_eq!(at([7_000, 0, 500]), Some(2));
    }

    #[test]
    fn standpoint_stays_in_rect_on_grid() {
        let rects = [
            grid(10, -10, 6, 10, 2),  // Bad a_flat_5: 3 × 5 m
            grid(0, -24, 16, 14, 2),  // Wohnzimmer a_flat_5: 8 × 7 m
            grid(16, -24, 8, 24, 0),  // Treppenhaus: 4 × 12 m
            grid(0, 6, 132, 14, 0),   // Straße: 66 × 7 m
            grid(0, 0, 2, 2, 0),      // 1 × 1 m: kein Platz für Versatz
            grid(-20, 30, 3, 40, -1), // 1,5 × 20 m im Keller
        ];
        for (i, rect) in rects.iter().enumerate() {
            let c = rect.center();
            let mut seen = std::collections::BTreeSet::new();
            for agent in 0..200 {
                let place = PlaceId(i as u32 * 31 + 5);
                let p = standpoint(AgentId(agent), PlaceArea::open(place, rect));
                // Fest und zustandslos.
                assert_eq!(p, standpoint(AgentId(agent), PlaceArea::open(place, rect)));
                assert_eq!(p.y, floor_y(rect.floor));
                let (dx, dz) = (p.x - c.x, p.z - c.z);
                assert!(dx.abs() <= STANDPOINT_MAX_OFFSET_M && dz.abs() <= STANDPOINT_MAX_OFFSET_M);
                assert!(
                    p.x >= rect.min_x + STANDPOINT_MARGIN_M || dx == 0.0,
                    "{rect:?} {p:?}"
                );
                assert!(
                    p.x <= rect.max_x - STANDPOINT_MARGIN_M || dx == 0.0,
                    "{rect:?} {p:?}"
                );
                assert!(
                    p.z >= rect.min_z + STANDPOINT_MARGIN_M || dz == 0.0,
                    "{rect:?} {p:?}"
                );
                assert!(
                    p.z <= rect.max_z - STANDPOINT_MARGIN_M || dz == 0.0,
                    "{rect:?} {p:?}"
                );
                assert!(rect.contains_plan(p, 0.0));
                assert_eq!((dx / STANDPOINT_STEP_M).fract(), 0.0);
                assert_eq!((dz / STANDPOINT_STEP_M).fract(), 0.0);
                seen.insert(((dx * 4.0) as i32, (dz * 4.0) as i32));
            }
            // Der Versatz streut, wo Platz ist.
            if i < 4 {
                assert!(seen.len() > 20, "{rect:?}: {}", seen.len());
            } else if i == 4 {
                assert_eq!(seen.len(), 1);
            }
        }
        // Der Versatz nutzt die volle Breite: ±1,5 m in großen Rechtecken,
        // ±1,0 m im 3 m breiten Bad.
        let street = grid(0, 6, 132, 14, 0);
        let max = (0..500)
            .map(|a| {
                (standpoint(AgentId(a), PlaceArea::open(PlaceId(1), &street)).x - street.center().x)
                    .abs()
            })
            .fold(0.0_f32, f32::max);
        assert_eq!(max, 1.5);
        let bath = grid(10, -10, 6, 10, 2);
        let max = (0..500)
            .map(|a| {
                (standpoint(AgentId(a), PlaceArea::open(PlaceId(1), &bath)).x - bath.center().x)
                    .abs()
            })
            .fold(0.0_f32, f32::max);
        assert_eq!(max, 1.0);
    }

    #[test]
    fn standpoint_depends_on_agent_and_place() {
        let rect = grid(0, -24, 16, 14, 2);
        let a = standpoint(AgentId(1), PlaceArea::open(PlaceId(10), &rect));
        let distinct_agents = (2..40)
            .filter(|&n| standpoint(AgentId(n), PlaceArea::open(PlaceId(10), &rect)) != a)
            .count();
        let distinct_places = (11..50)
            .filter(|&n| standpoint(AgentId(1), PlaceArea::open(PlaceId(n), &rect)) != a)
            .count();
        assert!(distinct_agents > 30 && distinct_places > 30);
    }

    /// Treppenhaus 4 × 12 m mit der Treppe von Haus A (x 9,5–11,9,
    /// z −7,7…−4,3): Kein Standpunkt liegt auf der Treppe oder näher als der
    /// Kapselradius daran; wer ohnehin frei stand, bleibt, wo er war.
    #[test]
    fn standpoint_avoids_blocked_areas() {
        let well = grid(16, -24, 8, 24, 0);
        let stairs = [PlaceRect::new(9.5, -7.7, 11.9, -4.3, 0)];
        let c = well.center();
        let (mut kept, mut moved) = (0, 0);
        for agent in 0..1_000 {
            let open = standpoint(AgentId(agent), PlaceArea::open(PlaceId(9), &well));
            let area = PlaceArea {
                place: PlaceId(9),
                rect: &well,
                blocked: &stairs,
            };
            let p = standpoint(AgentId(agent), area);
            assert_eq!(p, standpoint(AgentId(agent), area), "zustandslos");
            let s = &stairs[0];
            let r = STANDPOINT_CLEARANCE_M;
            assert!(
                p.x <= s.min_x - r
                    || p.x >= s.max_x + r
                    || p.z <= s.min_z - r
                    || p.z >= s.max_z + r,
                "{agent}: {p:?} auf der Treppe"
            );
            assert!(well.contains_plan(p, 0.0));
            let (dx, dz) = (p.x - c.x, p.z - c.z);
            assert!(dx.abs() <= STANDPOINT_MAX_OFFSET_M && dz.abs() <= STANDPOINT_MAX_OFFSET_M);
            assert_eq!((dx / STANDPOINT_STEP_M).fract(), 0.0);
            assert_eq!((dz / STANDPOINT_STEP_M).fract(), 0.0);
            assert_eq!(p.y, open.y);
            let open_is_free = open.x <= s.min_x - r
                || open.x >= s.max_x + r
                || open.z <= s.min_z - r
                || open.z >= s.max_z + r;
            if open_is_free {
                assert_eq!(p, open, "{agent}: frei und trotzdem versetzt");
                kept += 1;
            } else {
                moved += 1;
            }
        }
        assert!(kept > 100 && moved > 100, "{kept} / {moved}");
    }

    #[test]
    fn standpoint_falls_back_outside_the_offset_field() {
        // 1 × 8 m, die Mitte z 2…6 ganz gesperrt: Im Feld ±1,5 m ist nichts
        // frei. Nächster freier Rasterpunkt: z = 4 ∓ 2,5, bei Gleichstand das
        // kleinere z.
        let rect = grid(0, 0, 2, 16, 0);
        let block = [PlaceRect::new(0.0, 2.0, 1.0, 6.0, 0)];
        for agent in 0..50 {
            let area = PlaceArea {
                place: PlaceId(3),
                rect: &rect,
                blocked: &block,
            };
            assert_eq!(standpoint(AgentId(agent), area), Vec3::new(0.5, 0.0, 1.5));
        }
        // Alles gesperrt: Mittelpunkt.
        let all = [PlaceRect::new(-1.0, -1.0, 2.0, 9.0, 0)];
        let area = PlaceArea {
            place: PlaceId(3),
            rect: &rect,
            blocked: &all,
        };
        assert_eq!(standpoint(AgentId(1), area), rect.center());
    }

    /// Kosten für die Kanten auf dem Weg des Bäckers aus `a_flat_5` in die
    /// Backstube, gleiche Formel wie `compute_portal_cost`, mit den
    /// Rechtecken von `mini` nach der Teilung der Außenzonen (Issue #115,
    /// Kantentabelle im Snapshot `mini_edge_costs` in `city_content`). Der
    /// Abgleich mit allen Kanten des Ortsgraphen von `mini` steht in
    /// `city_scene` (`edge_cost_matches_execution` in `tests/mini_scene.rs`).
    #[test]
    fn portal_cost_matches_reference_values() {
        let sidewalk_a = grid(0, 0, 44, 6, 0);
        let main_street_west = grid(0, 6, 44, 14, 0);
        let sidewalk_d = grid(0, 20, 44, 6, 0);
        let bakehouse = grid(16, 26, 12, 14, 0);
        let stairs_0 = grid(16, -24, 8, 24, 0);
        let stairs_1 = grid(16, -24, 8, 24, 1);
        let door = EdgeKind::Door;
        let walk = EdgeKind::Sidewalk;
        let cost = |k, a, b, p| portal_cost_ticks(k, a, b, Some(p)).unwrap();
        assert_eq!(cost(door, &stairs_0, &sidewalk_a, (10.0, 0.0)), 125);
        // Querung: 1,5 m + 3,5 m, je 5 m bis zum Mittelpunkt.
        assert_eq!(cost(walk, &sidewalk_a, &main_street_west, (11.0, 3.0)), 80);
        assert_eq!(cost(walk, &main_street_west, &sidewalk_d, (11.0, 10.0)), 80);
        assert_eq!(cost(door, &sidewalk_d, &bakehouse, (11.0, 13.0)), 80);
        // Treppe: nur die Lauflänge (Portal im Mittelpunkt), 6,5 m bei 60 %.
        assert_eq!(
            cost(EdgeKind::Stairs, &stairs_1, &stairs_0, (10.0, -6.0)),
            173
        );
        // Längs zwischen zwei Abschnitten: 22 m von Mittelpunkt zu Mittelpunkt.
        let main_street = grid(44, 6, 44, 14, 0);
        assert_eq!(
            cost(walk, &main_street_west, &main_street, (22.0, 6.5)),
            352
        );
        // Richtung egal.
        assert_eq!(cost(walk, &main_street_west, &sidewalk_a, (11.0, 3.0)), 80);
        // Ohne Portal-Geometrie keine Kosten.
        assert_eq!(
            portal_cost_ticks(EdgeKind::Tram, &sidewalk_a, &main_street_west, None),
            None
        );
        assert_eq!(
            portal_cost_ticks(door, &stairs_0, &stairs_1, Some((10.0, -6.0))),
            None
        );
        assert_eq!(
            portal_cost_ticks(EdgeKind::Stairs, &sidewalk_a, &main_street_west, None),
            None
        );
        // Ohne Position: Gerade zwischen den Mittelpunkten (11 | 1,5) und
        // (11 | 11,5).
        assert_eq!(
            portal_cost_ticks(walk, &sidewalk_a, &sidewalk_d, None),
            Some(walk_cost_ticks(10.0))
        );
    }

    /// Die Kosten des gewählten Portals sind das Minimum der Kanten, die ein
    /// Ortsgraph mit denselben Kosten je Portal bekäme (`connect` je Portal
    /// wie in `DistrictLayout::compile`).
    #[test]
    fn cheapest_portal_matches_graph_minimum() {
        let a = grid(0, 0, 20, 10, 0);
        let b = grid(20, 0, 20, 10, 0);
        let options = [
            PortalOption {
                index: 0,
                kind: EdgeKind::Door,
                position: Some((10.0, 0.5)),
            },
            PortalOption {
                index: 1,
                kind: EdgeKind::Door,
                position: Some((10.0, 2.5)),
            },
            PortalOption {
                index: 2,
                kind: EdgeKind::Passage,
                position: Some((10.0, 4.5)),
            },
        ];
        let (pa, pb) = (PlaceId(1), PlaceId(2));
        let mut graph = PlaceGraph::new();
        for o in &options {
            let c = portal_cost_ticks(o.kind, &a, &b, o.position).unwrap();
            graph.connect(pa, pb, o.kind, c);
        }
        let min = graph
            .neighbors(pa)
            .iter()
            .filter(|e| e.to == pb)
            .map(|e| e.cost_ticks)
            .min();
        let (best, cost) = cheapest_portal(&a, &b, options).unwrap();
        assert_eq!(Some(cost), min);
        assert_eq!(
            best.index, 1,
            "Portal auf Höhe der Mittelpunkte ist am kürzesten"
        );
    }

    #[test]
    fn cheapest_portal_tie_break_is_smallest_index() {
        let a = grid(0, 0, 20, 10, 0);
        let b = grid(20, 0, 20, 10, 0);
        // Spiegelbildlich zur Mittellinie z = 2,5: gleiche Kosten.
        let north = PortalOption {
            index: 4,
            kind: EdgeKind::Door,
            position: Some((10.0, 1.0)),
        };
        let south = PortalOption {
            index: 9,
            kind: EdgeKind::Door,
            position: Some((10.0, 4.0)),
        };
        assert_eq!(
            portal_cost_ticks(north.kind, &a, &b, north.position),
            portal_cost_ticks(south.kind, &a, &b, south.position)
        );
        assert_eq!(cheapest_portal(&a, &b, [south, north]).unwrap().0.index, 4);
        assert_eq!(cheapest_portal(&a, &b, [north, south]).unwrap().0.index, 4);
        // Tram zählt nicht, auch nicht als einziger Kandidat.
        let tram = PortalOption {
            index: 0,
            kind: EdgeKind::Tram,
            position: None,
        };
        assert_eq!(cheapest_portal(&a, &b, [tram, south]).unwrap().0.index, 9);
        assert_eq!(cheapest_portal(&a, &b, [tram]), None);
    }

    fn door_leg() -> Leg {
        let living = grid(0, -24, 16, 14, 2);
        let bath = grid(10, -10, 6, 10, 2);
        leg_polyline(
            AGENT,
            PlaceArea::open(PlaceId(3), &living),
            PlaceArea::open(PlaceId(4), &bath),
            EdgeKind::Door,
            Some((6.5, -5.0)),
        )
    }

    #[test]
    fn leg_starts_and_ends_at_standpoints() {
        let living = grid(0, -24, 16, 14, 2);
        let bath = grid(10, -10, 6, 10, 2);
        let leg = door_leg();
        let start = standpoint(AGENT, PlaceArea::open(PlaceId(3), &living));
        let end = standpoint(AGENT, PlaceArea::open(PlaceId(4), &bath));
        assert_eq!(point_on_leg(&leg, 0.0).position, start);
        assert_eq!(point_on_leg(&leg, 1.0).position, end);
        // Begrenzt außerhalb von [0, 1].
        assert_eq!(point_on_leg(&leg, 1.5).position, end);
        assert_eq!(point_on_leg(&leg, -0.5).position, start);
        assert_eq!(leg.points[1], Vec3::new(6.5, floor_y(2), -5.0));
        // Am Übergang der Stücke liegt der Portalpunkt.
        let total = leg.lengths[0] + leg.lengths[1];
        let at_portal = point_on_leg(&leg, leg.lengths[0] / total);
        assert!(dist(at_portal.position, leg.points[1]) < 1e-4);
    }

    #[test]
    fn leg_position_is_continuous_and_uniform() {
        let leg = door_leg();
        let total = leg.lengths[0] + leg.lengths[1];
        let n = 1000;
        let mut prev = point_on_leg(&leg, 0.0);
        for i in 1..=n {
            let p = point_on_leg(&leg, i as f32 / n as f32);
            let step = dist(prev.position, p.position);
            // Stetig: kein Sprung, auch nicht am Portal (dort schneidet der
            // Schritt die Ecke ab und ist etwas kürzer).
            assert!(step <= total / n as f32 + 1e-4, "Schritt {i}: {step}");
            // Gleiches Tempo auf beiden Stücken: Schrittweite = Länge / n.
            if p.segment == prev.segment {
                assert!(
                    (step - total / n as f32).abs() < 1e-4,
                    "Schritt {i}: {step}"
                );
            }
            prev = p;
        }
    }

    #[test]
    fn direction_follows_segment() {
        let leg = door_leg();
        let first = point_on_leg(&leg, 0.01);
        let second = point_on_leg(&leg, 0.99);
        assert_eq!((first.segment, second.segment), (0, 1));
        for lp in [first, second] {
            let len = (lp.direction.x * lp.direction.x + lp.direction.z * lp.direction.z).sqrt();
            assert!((len - 1.0).abs() < 1e-5);
            assert_eq!(lp.direction.y, 0.0);
        }
        // Zweites Stück: vom Portal (6,5 | −5) nach Süden ins Bad.
        assert!(second.direction.z > 0.0);
    }

    #[test]
    fn stairs_change_height_linearly() {
        let upper = grid(16, -24, 8, 24, 2);
        let lower = grid(16, -24, 8, 24, 1);
        let leg = leg_polyline(
            AGENT,
            PlaceArea::open(PlaceId(20), &upper),
            PlaceArea::open(PlaceId(21), &lower),
            EdgeKind::Stairs,
            Some((10.0, -6.0)),
        );
        assert_eq!(leg.points[0].y, 6.0);
        assert_eq!(leg.points[2].y, 3.0);
        let n = 100;
        let mut prev = f32::INFINITY;
        for i in 0..=n {
            let f = i as f32 / n as f32;
            let y = point_on_leg(&leg, f).position.y;
            assert!((y - (6.0 - 3.0 * f)).abs() < 1e-5, "f = {f}: {y}");
            assert!(y <= prev);
            prev = y;
        }
        // Der Portalpunkt liegt auf der Schräge.
        let total = leg.lengths[0] + leg.lengths[1];
        let s = if total > 0.0 {
            leg.lengths[0] / total
        } else {
            0.5
        };
        assert!((leg.points[1].y - (6.0 - 3.0 * s)).abs() < 1e-5);
    }

    #[test]
    fn stairs_without_horizontal_length_still_climb() {
        // Ein Rechteck ohne Platz für Versatz: beide Standpunkte im
        // Mittelpunkt, Portal ebenda.
        let lower = grid(0, 0, 2, 2, 0);
        let upper = grid(0, 0, 2, 2, 1);
        let leg = leg_polyline(
            AGENT,
            PlaceArea::open(PlaceId(1), &lower),
            PlaceArea::open(PlaceId(2), &upper),
            EdgeKind::Stairs,
            Some((0.5, 0.5)),
        );
        assert_eq!(leg.lengths, [0.0, 0.0]);
        assert_eq!(point_on_leg(&leg, 0.25).position, Vec3::new(0.5, 0.75, 0.5));
        assert_eq!(point_on_leg(&leg, 1.0).position, Vec3::new(0.5, 3.0, 0.5));
        assert_eq!(point_on_leg(&leg, 0.25).direction, Vec3::ZERO);
    }

    #[test]
    fn leg_without_portal_position_goes_straight() {
        let a = grid(0, 0, 20, 10, 0);
        let b = grid(20, 0, 20, 10, 0);
        let leg = leg_polyline(
            AGENT,
            PlaceArea::open(PlaceId(1), &a),
            PlaceArea::open(PlaceId(2), &b),
            EdgeKind::Sidewalk,
            None,
        );
        let [s, m, e] = leg.points;
        assert!((m.x - (s.x + e.x) * 0.5).abs() < 1e-6 && (m.z - (s.z + e.z) * 0.5).abs() < 1e-6);
        assert!((leg.lengths[0] - leg.lengths[1]).abs() < 1e-4);
    }

    #[test]
    fn leg_ends_at_destination() {
        // Kante mit 100 Ticks, Ankunft bei Tick 1 000: Abfahrt 900.
        assert_eq!(leg_fraction(900.0, 1_000, 100), 0.0);
        assert_eq!(leg_fraction(850.0, 1_000, 100), 0.0);
        assert_eq!(leg_fraction(950.0, 1_000, 100), 0.5);
        assert_eq!(leg_fraction(1_000.0, 1_000, 100), 1.0);
        assert_eq!(leg_fraction(1_000.5, 1_000, 100), 1.0);
        assert_eq!(leg_fraction(5_000.0, 1_000, 100), 1.0);
        // Kosten 0 zählen wie 1 (`leg_ticks.max(1)` in der Ausführung),
        // Abfahrt vor Tick 0 wird nicht negativ.
        assert_eq!(leg_fraction(9.5, 10, 0), 0.5);
        assert_eq!(leg_fraction(0.0, 5, 100), 0.0);
        let leg = door_leg();
        let f = leg_fraction(1_000.0, 1_000, 100);
        assert_eq!(point_on_leg(&leg, f).position, leg.points[2]);
    }
}
