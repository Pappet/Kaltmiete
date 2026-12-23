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
//! Laufbreite 1,2 m, Podest 1,2 m tief. Das sind Rohmaße: Wo eine Treppenwand
//! steht, geht sie davon ab. Die Stufen sind Blöcke von einer Steigung Höhe
//! (nicht bis zum Boden), damit unter der Treppe des nächsten Stockwerks
//! Kopfhöhe bleibt.
//!
//! **Wände statt Geländer** ([`Stair::walls`]): Auf jedem Stockwerk, das eine
//! Treppe berührt, stehen Wände von [`STAIR_WALL_MM`] Dicke in ihrer
//! Grundfläche, vom Boden bis zur Decke: außen an Lauf 2, hinten am Podest und
//! zwischen den Läufen vom Antritt bis zum Podest. Wo eine Raumwand anliegt,
//! entfällt die eigene. Vorn bleibt die Treppe offen; nur im obersten
//! Stockwerk, wo über Lauf 1 kein weiterer Lauf beginnt, steht dort auch vorn
//! eine Wand. Stufen, Podest und Rampen reichen nur bis an die Wände. Licht
//! bleiben in `mini` 1,2 m an Lauf 1 (Kellertreppe 1,1 m), 1,0 m an Lauf 2 und
//! 1,1 m Tiefe am Podest.
//!
//! Die Grundfläche ändert sich nicht, also auch nicht Standpunkte, Möbel und
//! Wegkosten. Alle Wände liegen auf dem 0,1-m-Raster der Navigation, die
//! mittlere ganz auf der Seite von Lauf 2: Mitten auf der Grenze der Läufe
//! enthielte sie keine Zellmitte (Notiz 0036). Beide Läufe behalten so ihre
//! Mittellinie.

use crate::boxes::{BoxKind, GrayBox, PlanRect};
use crate::coords::{FLOOR_HEIGHT_MM, floor_elevation_mm, meters_to_mm};
use crate::walls::{Opening, WALL_BOTTOM_MM, WALL_HEIGHT_MM, WALL_THICKNESS_MM, WallAxis};
use crate::{CLEAR_HEIGHT_MM, Finding, Space};
use city_content::{DistrictDef, PortalKind};
use city_core::PlaceId;
use std::collections::BTreeMap;

/// Breite der Treppe quer zur Achse (zwei Läufe).
pub const STAIR_WIDTH_MM: i32 = 2_400;
/// Breite eines Laufs, Rohmaß ohne Abzug der Wände (licht: [`Stair::lanes`]).
pub const FLIGHT_WIDTH_MM: i32 = STAIR_WIDTH_MM / 2;
/// Länge der Treppe entlang der Achse (Läufe und Podest).
pub const STAIR_LENGTH_MM: i32 = 3_400;
/// Tiefe des Zwischenpodests entlang der Achse, Rohmaß.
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
/// Dicke der Wände um eine Treppe.
pub const STAIR_WALL_MM: i32 = 100;
/// Schrittweite, in der eine Treppe von einer Türvorzone weggeschoben wird.
pub const SHIFT_STEP_MM: i32 = 100;

/// Höhe der Oberkante nach Steigung `j` (0 … 2 × [`RISERS_PER_FLIGHT`])
/// über dem unteren Boden, auf ganze mm gerundet.
pub fn riser_height_mm(j: i32) -> i32 {
    let total = 2 * RISERS_PER_FLIGHT;
    ((f64::from(j) * f64::from(FLOOR_HEIGHT_MM)) / f64::from(total)).round() as i32
}

/// Seiten der Grundfläche, an denen keine Raumwand anliegt. Dort steht eine
/// Treppenwand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenSides {
    /// Außen an Lauf 1.
    pub first: bool,
    /// Außen an Lauf 2 (zum Durchgang).
    pub second: bool,
    /// Hinten am Podest.
    pub landing: bool,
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
    /// Offene Seiten im unteren Stockwerk.
    pub open_lower: OpenSides,
    /// Offene Seiten im oberen Stockwerk.
    pub open_upper: OpenSides,
    /// Eine Treppe des unteren Stockwerks führt darunter weiter; dort ist der
    /// Boden ausgespart.
    pub stair_below: bool,
    /// Im oberen Stockwerk beginnt darüber die nächste Treppe; sie bringt die
    /// Wände dort selbst mit.
    pub stair_above: bool,
}

impl Stair {
    /// Grundriss-Rechteck aus Koordinaten entlang (`u`) und quer (`v`) zur Achse.
    pub(crate) fn rect(&self, u0: i32, u1: i32, v0: i32, v1: i32) -> PlanRect {
        match self.axis {
            WallAxis::AlongX => PlanRect::new(u0, v0, u1, v1),
            WallAxis::AlongZ => PlanRect::new(v0, u0, v1, u1),
        }
    }

    /// Anfang der Grundfläche entlang der Achse (Antritt) und ihr Rand quer
    /// dazu an Lauf 1.
    const fn origin(&self) -> (i32, i32) {
        let f = self.footprint;
        match self.axis {
            WallAxis::AlongX => (f.x0, f.y1),
            WallAxis::AlongZ => (f.y0, f.x1),
        }
    }

    /// Lichte Breite der Läufe zwischen den Wänden: Lauf 1 und Lauf 2, jeweils
    /// von–bis quer zur Achse.
    pub fn lanes(&self) -> [(i32, i32); 2] {
        let (_, v_wall) = self.origin();
        let wall = |open: bool| if open { STAIR_WALL_MM } else { 0 };
        let split = v_wall - FLIGHT_WIDTH_MM;
        [
            (split, v_wall - wall(self.open_lower.first)),
            (
                v_wall - STAIR_WIDTH_MM + wall(self.open_lower.second),
                split - STAIR_WALL_MM,
            ),
        ]
    }

    /// Wände der Treppe auf ihren Stockwerken: im unteren immer, im oberen,
    /// wenn dort keine weitere Treppe beginnt.
    pub fn walls(&self) -> Vec<GrayBox> {
        let mut out = self.storey_walls(false);
        if !self.stair_above {
            out.extend(self.storey_walls(true));
        }
        out
    }

    /// Wände in einem Stockwerk. Oben (`top`) kommt die vordere über Lauf 1
    /// dazu. Über einer Aussparung reichen sie wie Raumwände bis zur Unterkante
    /// der Bodenplatte, unter einer bis zur Oberkante der Decke; sonst enden
    /// sie am Boden bzw. unter der Decke.
    fn storey_walls(&self, top: bool) -> Vec<GrayBox> {
        let (open, floor, place) = if top {
            (self.open_upper, self.floor + 1, self.upper)
        } else {
            (self.open_lower, self.floor, self.lower)
        };
        let y0 = if top || self.stair_below {
            WALL_BOTTOM_MM
        } else {
            0
        };
        let y1 = if top { CLEAR_HEIGHT_MM } else { WALL_HEIGHT_MM };
        let (u_start, v_wall) = self.origin();
        let u_end = u_start + STAIR_LENGTH_MM;
        let (v_outer, split) = (v_wall - STAIR_WIDTH_MM, v_wall - FLIGHT_WIDTH_MM);
        let wall = |open: bool| if open { STAIR_WALL_MM } else { 0 };
        // Rückwand und vordere Wand stoßen stumpf an die Seitenwände.
        let v0 = v_outer + wall(open.second);
        let v1 = v_wall - wall(open.first);
        let run = TREADS_PER_FLIGHT * TREAD_MM;
        [
            (open.second, (u_start, u_end, v_outer, v0)),
            (open.first, (u_start, u_end, v1, v_wall)),
            (open.landing, (u_end - STAIR_WALL_MM, u_end, v0, v1)),
            (true, (u_start, u_start + run, split - STAIR_WALL_MM, split)),
            (top, (u_start, u_start + STAIR_WALL_MM, split, v1)),
        ]
        .into_iter()
        .filter(|(stands, _)| *stands)
        .map(|(_, (u0, u1, v0, v1))| {
            let base = floor_elevation_mm(floor);
            GrayBox::over(
                BoxKind::StairWall,
                self.building.as_deref(),
                floor,
                Some(place),
                self.rect(u0, u1, v0, v1),
                base + y0,
                base + y1,
            )
        })
        .collect()
    }

    /// Stufen- und Podest-Boxen.
    pub fn boxes(&self) -> Vec<GrayBox> {
        let (u_start, _) = self.origin();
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
        let [wall_lane, inner_lane] = self.lanes();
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
        let back = if self.open_lower.landing {
            STAIR_WALL_MM
        } else {
            0
        };
        push(
            BoxKind::Landing,
            self.rect(
                u_start + run,
                u_start + STAIR_LENGTH_MM - back,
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
            open_lower: ALL_OPEN,
            open_upper: ALL_OPEN,
            stair_below: false,
            stair_above: false,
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
        stair.open_lower = open_sides(&stair.footprint, axis, &lower.rect);
        stair.open_upper = open_sides(&stair.footprint, axis, &upper.rect);
        out.push(stair);
    }
    link_stacks(&mut out);
    (out, findings)
}

const ALL_OPEN: OpenSides = OpenSides {
    first: true,
    second: true,
    landing: true,
};

/// Seiten einer Grundfläche, die nicht bündig an der Wand des Raums `room`
/// liegen.
fn open_sides(footprint: &PlanRect, axis: WallAxis, room: &PlanRect) -> OpenSides {
    let inner = room.grow(-WALL_THICKNESS_MM / 2);
    let f = footprint;
    match axis {
        WallAxis::AlongX => OpenSides {
            first: f.y1 != inner.y1,
            second: f.y0 != inner.y0,
            landing: f.x1 != inner.x1,
        },
        WallAxis::AlongZ => OpenSides {
            first: f.x1 != inner.x1,
            second: f.x0 != inner.x0,
            landing: f.y1 != inner.y1,
        },
    }
}

/// Vermerkt, welche Treppen übereinander weiterführen. Es zählt jede
/// Überschneidung der Grundflächen: Auch eine versetzte Treppe darüber soll
/// keine Wand der unteren in ihren Läufen haben.
fn link_stacks(stairs: &mut [Stair]) {
    let plans: Vec<(Option<String>, i8, PlanRect)> = stairs
        .iter()
        .map(|s| (s.building.clone(), s.floor, s.footprint))
        .collect();
    for s in stairs {
        let meets = |floor: i8| {
            plans
                .iter()
                .any(|(b, f, r)| *b == s.building && *f == floor && r.overlaps(&s.footprint))
        };
        (s.stair_below, s.stair_above) = (meets(s.floor - 1), meets(s.floor + 1));
    }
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
