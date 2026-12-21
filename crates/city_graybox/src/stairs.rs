//! Treppen (Notiz 0033, Entwurf M3 §1.3).
//!
//! Je `Stairs`-Portal eine **zweiläufige Podesttreppe**, Grundfläche
//! 2,4 × 3,4 m, mit der Längsachse entlang der langen Seite des
//! Treppenhauses, **an einer Längswand** (Vorrang Ost bzw. Süd) und entlang
//! der Achse auf der Portalposition zentriert. Das Treppenhaus ist der
//! Schnitt der Rechtecke beider Räume (bei der Kellertreppe also das
//! Treppenhaus des Erdgeschosses, nicht der ganze Keller).
//!
//! **Laufregel (fest, für alle gestapelten Treppen gleich):** Antritt und
//! Austritt liegen am Ende mit der kleineren Koordinate entlang der Achse
//! (Norden bzw. Westen), das Podest am anderen Ende. Lauf 1 liegt an der
//! Wand, Lauf 2 innen zum Durchgang hin. So stehen alle Treppen eines
//! Treppenhauses deckungsgleich übereinander; jede liegt im Höhenband
//! zwischen ihren beiden Stockwerken.
//!
//! Je Lauf 9 Steigungen (1,5 m / 9 ≈ 0,167 m) und 8 Auftritte zu 0,275 m,
//! Laufbreite 1,2 m, Podest 1,2 m tief. Die Stufen sind Blöcke von einer
//! Steigung Höhe (nicht bis zum Boden), damit unter der Treppe des nächsten
//! Stockwerks Kopfhöhe bleibt.

use crate::boxes::{BoxKind, GrayBox, PlanRect};
use crate::coords::{FLOOR_HEIGHT_MM, floor_elevation_mm, meters_to_mm};
use crate::walls::{Opening, WALL_THICKNESS_MM, WallAxis};
use crate::{Finding, Space};
use city_content::{DistrictDef, PortalKind};
use city_core::PlaceId;
use std::collections::BTreeMap;

/// Breite der Treppe quer zur Achse (zwei Läufe).
pub const STAIR_WIDTH_MM: i32 = 2_400;
/// Breite eines Laufs.
pub const FLIGHT_WIDTH_MM: i32 = STAIR_WIDTH_MM / 2;
/// Länge der Treppe entlang der Achse (Läufe und Podest).
pub const STAIR_LENGTH_MM: i32 = 3_400;
/// Tiefe des Zwischenpodests entlang der Achse.
pub const LANDING_DEPTH_MM: i32 = 1_200;
/// Dicke des Podests.
pub const LANDING_THICKNESS_MM: i32 = 200;
/// Steigungen je Lauf; zwei Läufe überwinden ein Stockwerk.
pub const RISERS_PER_FLIGHT: i32 = 9;
/// Auftritte je Lauf (die letzte Steigung führt aufs Podest bzw. den Boden).
pub const TREADS_PER_FLIGHT: i32 = RISERS_PER_FLIGHT - 1;
/// Auftrittstiefe.
pub const TREAD_MM: i32 = (STAIR_LENGTH_MM - LANDING_DEPTH_MM) / TREADS_PER_FLIGHT;
/// Mindestbreite des Durchgangs neben der Treppe.
pub const MIN_PASSAGE_MM: i32 = 1_200;
/// Schrittweite, in der eine Treppe von einer Türvorzone weggeschoben wird.
pub const SHIFT_STEP_MM: i32 = 100;

/// Höhe der Oberkante nach Steigung `j` (0 … 2 × [`RISERS_PER_FLIGHT`])
/// über dem unteren Boden, auf ganze mm gerundet.
pub fn riser_height_mm(j: i32) -> i32 {
    let total = 2 * RISERS_PER_FLIGHT;
    ((f64::from(j) * f64::from(FLOOR_HEIGHT_MM)) / f64::from(total)).round() as i32
}

/// Eine erzeugte Treppe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stair {
    /// Index des Portals in `DistrictDef::portals`.
    pub portal: usize,
    pub lower: PlaceId,
    pub upper: PlaceId,
    pub lower_key: String,
    pub upper_key: String,
    pub building: Option<String>,
    /// Unteres Stockwerk.
    pub floor: i8,
    /// Schnitt der Rechtecke beider Räume.
    pub stairwell: PlanRect,
    /// Grundfläche der Treppe; zugleich die Aussparung in der Decke des
    /// unteren und im Boden des oberen Stockwerks.
    pub footprint: PlanRect,
    /// Richtung der Läufe.
    pub axis: WallAxis,
    /// Freie Breite zwischen Treppe und gegenüberliegender Wandfläche.
    pub passage_mm: i32,
    /// Verschiebung entlang der Achse gegenüber der Portalposition.
    pub shift_mm: i32,
}

impl Stair {
    /// Grundriss-Rechteck aus Koordinaten entlang (`u`) und quer (`v`) zur Achse.
    pub(crate) fn rect(&self, u0: i32, u1: i32, v0: i32, v1: i32) -> PlanRect {
        match self.axis {
            WallAxis::AlongX => PlanRect::new(u0, v0, u1, v1),
            WallAxis::AlongZ => PlanRect::new(v0, u0, v1, u1),
        }
    }

    /// Stufen- und Podest-Boxen.
    pub fn boxes(&self) -> Vec<GrayBox> {
        let f = self.footprint;
        let (u_start, v_wall) = match self.axis {
            WallAxis::AlongX => (f.x0, f.y1),
            WallAxis::AlongZ => (f.y0, f.x1),
        };
        let base = floor_elevation_mm(self.floor);
        let mut out = Vec::new();
        let mut push = |kind, rect, y0, y1| {
            out.push(GrayBox::over(
                kind,
                self.building.as_deref(),
                self.floor,
                Some(self.lower),
                rect,
                base + y0,
                base + y1,
            ));
        };
        let wall_lane = (v_wall - FLIGHT_WIDTH_MM, v_wall);
        let inner_lane = (v_wall - STAIR_WIDTH_MM, v_wall - FLIGHT_WIDTH_MM);
        let run = TREADS_PER_FLIGHT * TREAD_MM;
        for k in 1..=TREADS_PER_FLIGHT {
            // Lauf 1 an der Wand, vom Antritt zum Podest.
            let u0 = u_start + (k - 1) * TREAD_MM;
            push(
                BoxKind::Stairs,
                self.rect(u0, u0 + TREAD_MM, wall_lane.0, wall_lane.1),
                riser_height_mm(k - 1),
                riser_height_mm(k),
            );
            // Lauf 2 innen, vom Podest zurück zum Austritt.
            let j = RISERS_PER_FLIGHT + k;
            let u1 = u_start + run - (k - 1) * TREAD_MM;
            push(
                BoxKind::Stairs,
                self.rect(u1 - TREAD_MM, u1, inner_lane.0, inner_lane.1),
                riser_height_mm(j - 1),
                riser_height_mm(j),
            );
        }
        let landing = riser_height_mm(RISERS_PER_FLIGHT);
        push(
            BoxKind::Landing,
            self.rect(
                u_start + run,
                u_start + STAIR_LENGTH_MM,
                inner_lane.0,
                wall_lane.1,
            ),
            landing - LANDING_THICKNESS_MM,
            landing,
        );
        out
    }
}

/// Treppen aus den `Stairs`-Portalen; `openings` liefern die Türvorzonen.
pub fn stairs(
    def: &DistrictDef,
    spaces: &[Space],
    openings: &[Opening],
) -> (Vec<Stair>, Vec<Finding>) {
    let by_key: BTreeMap<&str, &Space> = spaces.iter().map(|s| (s.key.as_str(), s)).collect();
    let mut out = Vec::new();
    let mut findings = Vec::new();
    for (index, portal) in def.portals.iter().enumerate() {
        if portal.kind != PortalKind::Stairs {
            continue;
        }
        let pair = || (portal.a.clone(), portal.b.clone());
        let (Some(a), Some(b)) = (by_key.get(portal.a.as_str()), by_key.get(portal.b.as_str()))
        else {
            let (a, b) = pair();
            findings.push(Finding::PortalWithoutRect { a, b });
            continue;
        };
        let (lower, upper) = if a.floor <= b.floor { (a, b) } else { (b, a) };
        if upper.floor - lower.floor != 1 {
            let (a, b) = pair();
            findings.push(Finding::StairsSkipFloors { a, b });
            continue;
        }
        let Some((px, py)) = portal.position else {
            let (a, b) = pair();
            findings.push(Finding::PortalWithoutPosition { a, b });
            continue;
        };
        let Some(stairwell) = lower.rect.intersect(&upper.rect) else {
            let (a, b) = pair();
            findings.push(Finding::StairsWithoutStairwell { a, b });
            continue;
        };
        let inner = stairwell.grow(-WALL_THICKNESS_MM / 2);
        // Lange Seite des Treppenhauses; bei gleichen Seiten Ost.
        let axis = if inner.width() > inner.depth() {
            WallAxis::AlongX
        } else {
            WallAxis::AlongZ
        };
        let (along_min, along_max, across_min, across_max, p_along) = match axis {
            WallAxis::AlongX => (inner.x0, inner.x1, inner.y0, inner.y1, px),
            WallAxis::AlongZ => (inner.y0, inner.y1, inner.x0, inner.x1, py),
        };
        if along_max - along_min < STAIR_LENGTH_MM || across_max - across_min < STAIR_WIDTH_MM {
            let (a, b) = pair();
            findings.push(Finding::StairsDoNotFit { a, b });
            continue;
        }
        let passage_mm = across_max - across_min - STAIR_WIDTH_MM;
        if passage_mm < MIN_PASSAGE_MM {
            let (a, b) = pair();
            findings.push(Finding::StairsPassageTooNarrow { a, b, passage_mm });
        }

        let centered = meters_to_mm(f64::from(p_along)) - STAIR_LENGTH_MM / 2;
        let last = along_max - STAIR_LENGTH_MM;
        let base = centered.clamp(along_min, last);
        let aprons: Vec<PlanRect> = openings
            .iter()
            .filter(|o| {
                [lower.place, upper.place]
                    .iter()
                    .any(|p| *p == o.a || *p == o.b)
            })
            .map(Opening::apron)
            .collect();
        let mut stair = Stair {
            portal: index,
            lower: lower.place,
            upper: upper.place,
            lower_key: lower.key.clone(),
            upper_key: upper.key.clone(),
            building: lower.building.clone(),
            floor: lower.floor,
            stairwell,
            footprint: PlanRect::new(0, 0, 0, 0),
            axis,
            passage_mm,
            shift_mm: 0,
        };
        let place = |stair: &mut Stair, start: i32| {
            stair.footprint = stair.rect(
                start,
                start + STAIR_LENGTH_MM,
                across_max - STAIR_WIDTH_MM,
                across_max,
            );
            stair.shift_mm = start - centered;
            aprons.iter().all(|a| !a.overlaps(&stair.footprint))
        };
        // Verschieben in 0,1-m-Schritten, kleinste Verschiebung zuerst,
        // bei gleichem Betrag in Achsrichtung.
        let reach = (last - along_min) / SHIFT_STEP_MM + 1;
        let candidates = (0..=reach)
            .flat_map(|k| [k, -k])
            .map(|k| base + k * SHIFT_STEP_MM);
        let mut fits = false;
        for start in candidates {
            if (along_min..=last).contains(&start) && place(&mut stair, start) {
                fits = true;
                break;
            }
        }
        if !fits {
            place(&mut stair, base);
            let (a, b) = pair();
            findings.push(Finding::StairsBlockDoor { a, b });
        }
        out.push(stair);
    }
    (out, findings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimensions_add_up() {
        assert_eq!(TREAD_MM, 275);
        assert_eq!(
            TREADS_PER_FLIGHT * TREAD_MM + LANDING_DEPTH_MM,
            STAIR_LENGTH_MM
        );
        assert_eq!(riser_height_mm(0), 0);
        assert_eq!(riser_height_mm(1), 167);
        assert_eq!(riser_height_mm(RISERS_PER_FLIGHT), 1_500);
        assert_eq!(riser_height_mm(2 * RISERS_PER_FLIGHT), FLOOR_HEIGHT_MM);
    }

    /// Die Wegkosten der Treppen (`city_nav::STAIR_PATH_METERS_PER_FLOOR`,
    /// Issue #115) folgen aus dieser Geometrie: zwei schräge Läufe und die
    /// Querung des Podests von Laufmitte zu Laufmitte (eine Laufbreite).
    #[test]
    fn stair_path_constant_matches_geometry() {
        let run = f64::from(TREADS_PER_FLIGHT * TREAD_MM) / 1000.0;
        let rise = f64::from(riser_height_mm(RISERS_PER_FLIGHT)) / 1000.0;
        let landing = f64::from(FLIGHT_WIDTH_MM) / 1000.0;
        assert_eq!((run, rise, landing), (2.2, 1.5, 1.2));
        let path = 2.0 * (run * run + rise * rise).sqrt() + landing;
        assert!(
            (path - city_nav::STAIR_PATH_METERS_PER_FLOOR).abs() <= 0.05,
            "Lauflänge {path} m"
        );
    }
}
