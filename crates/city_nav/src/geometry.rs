//! Geometrie eines Viertels für die Bewegung in LOD 0 (Aufgabe 3.4).
//!
//! Reine, besitzende Daten in ganzen mm: [`NavGeometry`] trägt alles, was die
//! Simulation für Körperwege braucht (Kacheln, Rechtecke, Portalpunkte,
//! Portalwahl je Ortspaar, Slots). Erzeugt wird sie beim Aufrufer von
//! `city_graybox::nav_geometry`; so hängt `city_sim` nicht von `city_graybox`
//! ab. Nur sortierte `Vec`, keine Maps.
//!
//! [`standpoint_mm`] ist die ganzzahlige Fassung von
//! [`crate::motion::standpoint`]: Der Standpunkt eines Körpers geht in den
//! Zustands-Hash ein, deshalb rechnet sie ohne Gleitkomma.

use crate::backend::{AgentShape, NavBuildInput, NavSettings, TileId};
use crate::graph::EdgeKind;
use crate::motion::splitmix64;
use city_core::{AgentId, PlaceId};

/// Punkt eines Portals in einer Kachel (`tile: None`: Lochkante oben an der
/// Treppe, in keiner Kachel begehbar).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NavPoint {
    pub tile: Option<TileId>,
    /// Weltpunkt `[X, Y, Z]` in mm.
    pub point_mm: [i32; 3],
}

/// Übergabepunkte eines Portals.
///
/// | Art | Punkte |
/// | --- | --- |
/// | Tür, Durchgang | `[(a, Türmitte), (b, Türmitte)]` |
/// | Gehweg | `[(a, Position), (b, Position)]` auf Höhe 0 |
/// | Treppe | `[(unten, Antritt), (unten, Lauf 2 oben), (None, Lochkante), (oben, Austritt)]` |
/// | Tram | keine |
///
/// **Feste Stücke außerhalb von `find_path`:** Lauf 2 oben → Lochkante →
/// Austritt (und rückwärts) sowie das Endstück Zugangspunkt → Slot. Sie
/// liegen nicht auf begehbaren Zellen; 3.4 prüft sie getrennt (gegen
/// `city_graybox::colliders::stair_ramps` bzw. die Slot-Pose).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavPortal {
    /// Index in `DistrictDef::portals`.
    pub portal: usize,
    pub kind: EdgeKind,
    pub a: PlaceId,
    pub b: PlaceId,
    pub points: Vec<NavPoint>,
}

/// Kachel eines Orts mit ihrer Bau-Eingabe.
#[derive(Clone, Debug)]
pub struct NavGeoTile {
    pub tile: TileId,
    pub place: PlaceId,
    pub input: NavBuildInput,
}

/// Rechteck eines Orts mit Kachel, in mm.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavPlace {
    pub place: PlaceId,
    pub tile: TileId,
    /// `[min_x, min_z, max_x, max_z]`.
    pub rect_mm: [i32; 4],
    pub floor: i8,
    /// Höhe der Bodenoberkante.
    pub floor_mm: i32,
    /// Flächen ohne Standpunkt (Treppenläufe und Treppenlöcher), wie
    /// [`crate::motion::PlaceArea::blocked`].
    pub blocked_mm: Vec<[i32; 4]>,
}

/// Körperhaltung an einem Slot. Eigener Typ, weil `city_nav` nicht von
/// `city_content` abhängt (Notiz 0006). Nur für die Ansicht, nicht im Hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavSlotPose {
    Lie,
    Sit,
    Stand,
    Kneel,
}

/// Nutzungsplatz eines platzierten Objekts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavSlot {
    pub district: String,
    pub object_key: String,
    pub slot: String,
    pub place: PlaceId,
    /// Weltpunkt `[X, Y, Z]` in mm; oft selbst nicht begehbar (Bett).
    pub point_mm: [i32; 3],
    /// Blickrichtung in Hundertstel Grad (0 = Norden, positiv gegen den
    /// Uhrzeigersinn von oben).
    pub yaw_cdeg: i32,
    /// Zugangspunkte im Grundriss `[x, z]`, der erste zuerst.
    pub access_mm: Vec<[i32; 2]>,
    pub pose: NavSlotPose,
}

/// Nav-Geometrie eines Viertels.
#[derive(Clone, Debug)]
pub struct NavGeometry {
    pub settings: NavSettings,
    pub agent: AgentShape,
    /// Je Ort mit Rechteck eine Kachel, nach `PlaceId`.
    pub tiles: Vec<NavGeoTile>,
    /// Dieselben Orte wie `tiles`, nach `PlaceId`.
    pub places: Vec<NavPlace>,
    /// Nach [`NavPortal::portal`].
    pub portals: Vec<NavPortal>,
    /// Gewähltes Portal je gerichtetem Ortspaar
    /// ([`crate::motion::cheapest_portal`]), beide Richtungen, nach Paar. Der
    /// Wert ist [`NavPortal::portal`], **nicht** die Stelle in `portals`.
    /// Tram und Orte ohne Kachel fehlen.
    pub pair_portal: Vec<((PlaceId, PlaceId), usize)>,
    /// Nach (`district`, `object_key`, `slot`).
    pub slots: Vec<NavSlot>,
}

impl NavGeometry {
    /// Rechteck eines Orts; `None` ohne Kachel.
    pub fn place(&self, place: PlaceId) -> Option<&NavPlace> {
        self.places
            .binary_search_by_key(&place, |p| p.place)
            .ok()
            .map(|i| &self.places[i])
    }

    /// Portal der Kante `from → to`; `None` für Tram und Orte ohne Kachel.
    /// `a`/`b` und die Reihenfolge der Punkte sind die des Portals, nicht die
    /// der Laufrichtung.
    pub fn portal_between(&self, from: PlaceId, to: PlaceId) -> Option<&NavPortal> {
        let pair = self
            .pair_portal
            .binary_search_by_key(&(from, to), |&(pair, _)| pair)
            .ok()?;
        let portal = self.pair_portal[pair].1;
        self.portals
            .binary_search_by_key(&portal, |p| p.portal)
            .ok()
            .map(|i| &self.portals[i])
    }
}

/// [`crate::motion::STANDPOINT_MAX_OFFSET_M`] in mm.
pub const STANDPOINT_MAX_OFFSET_MM: i32 = 1_500;
/// [`crate::motion::STANDPOINT_STEP_M`] in mm.
pub const STANDPOINT_STEP_MM: i32 = 250;
/// [`crate::motion::STANDPOINT_MARGIN_M`] in mm.
pub const STANDPOINT_MARGIN_MM: i32 = 500;
/// [`crate::motion::STANDPOINT_CLEARANCE_M`] in mm.
pub const STANDPOINT_CLEARANCE_MM: i32 = 300;

/// Standpunkt von `agent` in `place` als Weltpunkt `[X, Y, Z]` in mm: dieselbe
/// Regel wie [`crate::motion::standpoint`] (gleicher Hash, gleiches Raster),
/// ganzzahlig. Gerechnet wird in halben mm, damit der Mittelpunkt exakt ist;
/// das Ergebnis rundet zu −∞.
///
/// Ein Rasterpunkt genau [`STANDPOINT_CLEARANCE_MM`] neben einer gesperrten
/// Fläche gilt als frei. Die Gleitkomma-Fassung entscheidet diesen Grenzfall
/// je nach Rundung der Kante; `mini` hat dabei keine Abweichung
/// (`city_scene/tests/mini_nav_geometry.rs`).
pub fn standpoint_mm(agent: AgentId, place: &NavPlace) -> [i32; 3] {
    // Alle Längen mit dem Zusatz `2` in halben mm.
    let [x0, z0, x1, z1] = place.rect_mm.map(i64::from);
    let (cx2, cz2) = (x0 + x1, z0 + z1);
    let step2 = 2 * i64::from(STANDPOINT_STEP_MM);
    let steps = |size: i64, limit: Option<i32>| {
        // Halbe Ausdehnung in halben mm = ganze Ausdehnung in mm.
        let room2 = size - 2 * i64::from(STANDPOINT_MARGIN_MM);
        let room2 = limit.map_or(room2, |l| room2.min(2 * i64::from(l)));
        room2.max(0) / step2
    };
    let pick = |bits: u32, n: i64| i64::from(bits) % (2 * n + 1) - n;
    let clear = i64::from(STANDPOINT_CLEARANCE_MM);
    let free = |(kx, kz): (i64, i64)| {
        let (x2, z2) = (cx2 + kx * step2, cz2 + kz * step2);
        place.blocked_mm.iter().all(|b| {
            let [bx0, bz0, bx1, bz1] = b.map(i64::from);
            x2 <= 2 * (bx0 - clear)
                || x2 >= 2 * (bx1 + clear)
                || z2 <= 2 * (bz0 - clear)
                || z2 >= 2 * (bz1 + clear)
        })
    };
    let point = |(kx, kz): (i64, i64)| {
        [
            (cx2 + kx * step2).div_euclid(2) as i32,
            place.floor_mm,
            (cz2 + kz * step2).div_euclid(2) as i32,
        ]
    };
    let h = splitmix64((u64::from(agent.raw()) << 32) | u64::from(place.place.raw()));
    let limit = Some(STANDPOINT_MAX_OFFSET_MM);
    let (nx, nz) = (steps(x1 - x0, limit), steps(z1 - z0, limit));
    let first = (pick(h as u32, nx), pick((h >> 32) as u32, nz));
    if free(first) {
        return point(first);
    }
    // Freie Rasterpunkte im Feld, Zeile für Zeile.
    let cells =
        |nx: i64, nz: i64| (-nz..=nz).flat_map(move |kz| (-nx..=nx).map(move |kx| (kx, kz)));
    let count = cells(nx, nz).filter(|&c| free(c)).count() as u64;
    if count > 0 {
        let index = splitmix64(h) % count;
        return cells(nx, nz)
            .filter(|&c| free(c))
            .nth(index as usize)
            .map(point)
            .expect("index < count");
    }
    let (wx, wz) = (steps(x1 - x0, None), steps(z1 - z0, None));
    cells(wx, wz)
        .filter(|&c| free(c))
        .min_by_key(|&(kx, kz)| (kx * kx + kz * kz, kz, kx))
        .map_or_else(|| point((0, 0)), point)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::{
        PlaceArea, PlaceRect, STANDPOINT_CLEARANCE_M, STANDPOINT_MARGIN_M, STANDPOINT_MAX_OFFSET_M,
        STANDPOINT_STEP_M, standpoint,
    };

    fn rect_m(r: [i32; 4], floor: i8) -> PlaceRect {
        let m = |v: i32| (f64::from(v) / 1000.0) as f32;
        PlaceRect::new(m(r[0]), m(r[1]), m(r[2]), m(r[3]), floor)
    }

    fn place(id: u32, rect_mm: [i32; 4], floor: i8, blocked_mm: Vec<[i32; 4]>) -> NavPlace {
        NavPlace {
            place: PlaceId(id),
            tile: TileId(id),
            rect_mm,
            floor,
            floor_mm: i32::from(floor) * 3_000,
            blocked_mm,
        }
    }

    #[test]
    fn standpoint_constants_match_motion() {
        for (mm, m) in [
            (STANDPOINT_MAX_OFFSET_MM, STANDPOINT_MAX_OFFSET_M),
            (STANDPOINT_STEP_MM, STANDPOINT_STEP_M),
            (STANDPOINT_MARGIN_MM, STANDPOINT_MARGIN_M),
            (STANDPOINT_CLEARANCE_MM, STANDPOINT_CLEARANCE_M),
        ] {
            assert_eq!(mm, (f64::from(m) * 1000.0).round() as i32);
        }
    }

    /// Ganzzahliger Standpunkt gegen die Gleitkomma-Fassung (auf mm
    /// gerundet): höchstens 1 mm Abweichung, in allen drei Zweigen (Hash,
    /// Ausweichen im Feld, nächster freier Punkt außerhalb) und im Rückfall
    /// auf die Mitte.
    #[test]
    fn standpoint_mm_matches() {
        let cases = [
            // Ohne gesperrte Flächen: Bad, Wohnzimmer, Straße, 1 × 1 m, Keller.
            place(5, [5_000, -5_000, 8_000, 0], 2, vec![]),
            place(36, [0, -12_000, 8_000, -5_000], 2, vec![]),
            place(67, [0, 3_000, 66_000, 10_000], 0, vec![]),
            place(98, [0, 0, 1_000, 1_000], 0, vec![]),
            place(129, [-10_000, 15_000, -8_500, 35_000], -1, vec![]),
            // Ungerade Summe der Kanten: Mittelpunkt auf halbem mm.
            place(130, [-3_001, -7_004, 2_000, 1_001], 1, vec![]),
            // Treppenhaus mit Treppe, auch mit zweien.
            place(
                9,
                [8_000, -12_000, 12_000, 0],
                0,
                vec![[9_500, -7_710, 11_900, -4_310]],
            ),
            place(
                10,
                [8_000, -12_000, 12_000, 0],
                1,
                vec![
                    [9_500, -7_710, 11_900, -4_310],
                    [8_000, -6_110, 9_010, -5_110],
                ],
            ),
            // Mitte ganz gesperrt: nächster freier Punkt außerhalb des Felds.
            place(3, [0, 0, 1_000, 8_000], 0, vec![[0, 2_000, 1_000, 6_000]]),
            // Alles gesperrt: Mittelpunkt.
            place(4, [0, 0, 1_000, 8_000], 0, vec![[0, 0, 1_000, 8_000]]),
        ];
        let mut dodged = 0;
        for case in &cases {
            let rect = rect_m(case.rect_mm, case.floor);
            let blocked: Vec<PlaceRect> = case
                .blocked_mm
                .iter()
                .map(|&b| rect_m(b, case.floor))
                .collect();
            let area = PlaceArea {
                place: case.place,
                rect: &rect,
                blocked: &blocked,
            };
            let open = NavPlace {
                blocked_mm: vec![],
                ..case.clone()
            };
            for agent in (0..1_000).map(AgentId) {
                let got = standpoint_mm(agent, case);
                let p = standpoint(agent, area);
                let want = [p.x, p.y, p.z].map(|v| (f64::from(v) * 1000.0).round() as i32);
                assert!(
                    got.iter().zip(want).all(|(g, w)| (g - w).abs() <= 1),
                    "{case:?}, {agent:?}: {got:?} statt {want:?}"
                );
                dodged += usize::from(got != standpoint_mm(agent, &open));
            }
        }
        assert!(dodged > 1_000, "{dodged}");
        assert_eq!(standpoint_mm(AgentId(1), &cases[8])[2], 1_500);
        assert_eq!(standpoint_mm(AgentId(1), &cases[9]), [500, 0, 4_000]);
    }

    #[test]
    fn portal_lookup_uses_the_definition_index() {
        let (a, b, c) = (PlaceId(1), PlaceId(2), PlaceId(3));
        let portal = |portal, a, b| NavPortal {
            portal,
            kind: EdgeKind::Door,
            a,
            b,
            points: vec![],
        };
        let settings = NavSettings::default();
        let geo = NavGeometry {
            agent: AgentShape {
                radius: settings.agent_radius,
                height: settings.agent_height,
            },
            settings,
            tiles: vec![],
            places: vec![place(1, [0, 0, 1_000, 1_000], 0, vec![])],
            // Portal 1 fehlt (Ort unbekannt): Stelle und Index gehen auseinander.
            portals: vec![portal(0, a, b), portal(2, c, b)],
            pair_portal: vec![((a, b), 0), ((b, a), 0), ((b, c), 2), ((c, b), 2)],
            slots: vec![],
        };
        assert_eq!(geo.portal_between(b, c).unwrap().portal, 2);
        assert_eq!(geo.portal_between(b, a), Some(&geo.portals[0]));
        assert!(geo.portal_between(a, c).is_none());
        assert_eq!(geo.place(a).unwrap().tile, TileId(1));
        assert!(geo.place(b).is_none());
    }
}
