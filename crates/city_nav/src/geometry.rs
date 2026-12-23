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
//! Zustands-Hash ein, deshalb rechnet sie ohne Gleitkomma. Aus demselben Grund
//! gibt es hier [`leg_point_mm`], den Punkt eines Reisenden in LOD 2:
//! Daran hängt, wer in LOD 0 kommt und wo sein Körper beginnt.

use crate::backend::{AgentShape, NavBuildInput, NavSettings, TileId};
use crate::graph::EdgeKind;
use crate::motion::{PlaceBox, splitmix64};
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
    /// `PortalDef::position` im Grundriss `[x, z]`: Über diesen Punkt führt
    /// die Linie, die LOD 2 zeigt ([`leg_point_mm`]). Bei Treppen und
    /// Türen in der Wand ein anderer als die Übergabepunkte.
    pub plan_mm: Option<[i32; 2]>,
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

impl NavPlace {
    /// Grundriss für [`crate::motion::place_at`].
    pub const fn place_box(&self) -> PlaceBox {
        PlaceBox {
            place: self.place,
            floor_mm: self.floor_mm,
            rect_mm: self.rect_mm,
        }
    }

    /// Hält `p` im Grundriss so viel Abstand zum Rand und zu den gesperrten
    /// Flächen wie ein Standpunkt ([`STANDPOINT_MARGIN_MM`],
    /// [`STANDPOINT_CLEARANCE_MM`])?
    pub fn has_room_at(&self, [x, _, z]: [i32; 3]) -> bool {
        let inside = |[x0, z0, x1, z1]: [i32; 4], margin: i32| {
            (x0 + margin..=x1 - margin).contains(&x) && (z0 + margin..=z1 - margin).contains(&z)
        };
        // Genau im Abstand ist frei, wie beim Standpunkt.
        let mut blocked = self.blocked_mm.iter();
        inside(self.rect_mm, STANDPOINT_MARGIN_MM)
            && !blocked.any(|&b| inside(b, 1 - STANDPOINT_CLEARANCE_MM))
    }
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

/// Größter waagerechter Abstand eines Ausweichpunkts von dem Punkt, den er
/// ersetzt.
pub const SIDE_RADIUS_MM: i32 = 1_000;

/// Ausweichpunkte um `center`, ohne ihn selbst: das Raster der Standpunkte
/// ([`STANDPOINT_STEP_MM`]) bis [`SIDE_RADIUS_MM`], 48 Punkte auf der Höhe von
/// `center`. Der nächste zuerst, bei Gleichstand nach Z, dann nach X. Ob einer
/// begehbar ist, prüft der Aufrufer.
pub fn side_points([x, y, z]: [i32; 3]) -> impl Iterator<Item = [i32; 3]> {
    let n = SIDE_RADIUS_MM / STANDPOINT_STEP_MM;
    let mut steps: Vec<(i32, i32, i32)> = (-n..=n)
        .flat_map(|kz| (-n..=n).map(move |kx| (kx * kx + kz * kz, kz, kx)))
        .filter(|&(d2, ..)| (1..=n * n).contains(&d2))
        .collect();
    steps.sort_unstable();
    steps
        .into_iter()
        .map(move |(_, kz, kx)| [x + kx * STANDPOINT_STEP_MM, y, z + kz * STANDPOINT_STEP_MM])
}

/// Punkt, den LOD 2 nach `elapsed` von `cost` Ticks auf der Kante
/// `from → to` zeigt, und ob er schon hinter dem Portal liegt. Dieselbe Regel
/// wie [`crate::motion::leg_polyline`] mit [`crate::motion::point_on_leg`]
/// (Standpunkt → Portalposition → Standpunkt, Höhe linear über den ganzen
/// Weg), ganzzahlig und auf rund 2 mm genau.
///
/// Mit diesem Punkt entscheidet die Simulation, wer in LOD 0 kommt; er liegt
/// oft nicht auf dem Netz, siehe [`project_leg_point`].
pub fn leg_point_mm(
    agent: AgentId,
    from: &NavPlace,
    to: &NavPlace,
    portal: &NavPortal,
    elapsed: u64,
    cost: u64,
) -> ([i32; 3], bool) {
    let (a, b) = (standpoint_mm(agent, from), standpoint_mm(agent, to));
    let [px, pz] = portal
        .plan_mm
        .unwrap_or([a[0].midpoint(b[0]), a[2].midpoint(b[2])]);
    let cost = cost.max(1);
    let elapsed = elapsed.min(cost);
    let y = lerp(a[1], b[1], elapsed, cost);
    let (plan_a, plan_b, mid) = ([a[0], a[2]], [b[0], b[2]], [px, pz]);
    let lengths = [plan_len(plan_a, mid), plan_len(mid, plan_b)];
    let total = lengths[0] + lengths[1];
    let along = (u128::from(total) * u128::from(elapsed) / u128::from(cost)) as u64;
    let (beyond, p, q, offset, len) = if total == 0 {
        (2 * elapsed >= cost, plan_a, plan_b, 0, 1)
    } else if along < lengths[0] || lengths[1] == 0 {
        (false, plan_a, mid, along, lengths[0])
    } else {
        (true, mid, plan_b, along - lengths[0], lengths[1])
    };
    let [x, z] = std::array::from_fn(|k| lerp(p[k], q[k], offset, len));
    ([x, y, z], beyond)
}

/// Startpunkt eines Körpers, der mitten auf der Kante `from → to` entsteht:
/// der Punkt `at` aus [`leg_point_mm`], mit `nearest` auf das Netz gezogen,
/// und seine Kachel. Tür, Durchgang und Gehweg nehmen die Kachel der
/// Portalseite. Eine Treppe nimmt die Kachel, in der das Netz näher liegt
/// (räumlich, bei Gleichstand `from`): Die Linie von LOD 2 geht schräg durch
/// die Luft, der Lauf gehört ganz zur unteren Kachel. `None`, wenn `nearest`
/// nichts findet.
pub fn project_leg_point(
    from: &NavPlace,
    to: &NavPlace,
    portal: &NavPortal,
    (point, beyond): ([i32; 3], bool),
    nearest: impl Fn(TileId, [i32; 3]) -> Option<[i32; 3]>,
) -> Option<([i32; 3], TileId)> {
    let on = |tile: TileId| nearest(tile, point).map(|p| (p, tile));
    if portal.kind != EdgeKind::Stairs {
        return on(if beyond { to } else { from }.tile);
    }
    let distance = |p: [i32; 3]| -> u64 {
        (0..3)
            .map(|k| u64::from(p[k].abs_diff(point[k])).pow(2))
            .sum()
    };
    [on(from.tile), on(to.tile)]
        .into_iter()
        .flatten()
        .min_by_key(|&(p, _)| distance(p))
}

/// Länge im Grundriss, abgerundet.
fn plan_len(a: [i32; 2], b: [i32; 2]) -> u64 {
    (0..2)
        .map(|k| u64::from(a[k].abs_diff(b[k])).pow(2))
        .sum::<u64>()
        .isqrt()
}

/// `a + (b − a) × part / whole`, zu −∞ gerundet.
fn lerp(a: i32, b: i32, part: u64, whole: u64) -> i32 {
    let delta = i128::from(b) - i128::from(a);
    let step = (delta * i128::from(part)).div_euclid(i128::from(whole));
    (i128::from(a) + step) as i32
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

    /// 48 verschiedene Punkte im Umkreis von 1 m, der nächste zuerst.
    #[test]
    fn side_points_are_sorted_and_within_reach() {
        let center = [-3_100, 80, 7_050];
        let points: Vec<_> = side_points(center).collect();
        assert_eq!(points.len(), 48);
        assert_eq!(points[0], [-3_100, 80, 6_800]);
        assert_eq!(points[1], [-3_350, 80, 7_050]);
        assert_eq!(points[47], [-3_100, 80, 8_050]);
        let key = |p: &[i32; 3]| {
            let (dx, dz) = (p[0] - center[0], p[2] - center[2]);
            (dx * dx + dz * dz, dz, dx)
        };
        assert!(points.windows(2).all(|w| key(&w[0]) < key(&w[1])));
        let reach = SIDE_RADIUS_MM * SIDE_RADIUS_MM;
        assert!(
            points
                .iter()
                .all(|p| p[1] == 80 && (1..=reach).contains(&key(p).0))
        );
    }

    /// Rand 500 mm, gesperrte Fläche 300 mm, genau im Abstand ist frei. Ein
    /// Standpunkt, der nicht auf die Mitte zurückfällt, hat immer Platz.
    #[test]
    fn room_like_a_standpoint() {
        let stairs = vec![[9_500, -7_710, 11_900, -4_310]];
        let hall = place(9, [8_000, -12_000, 12_000, 0], 0, stairs);
        let at = |x, z| hall.has_room_at([x, 0, z]);
        assert!(at(8_500, -11_500) && at(11_500, -500));
        assert!(!at(8_499, -11_500) && !at(8_500, -11_501));
        assert!(!at(11_501, -500) && !at(11_500, -499));
        assert!(at(9_200, -6_000) && !at(9_201, -6_000));
        assert!(at(10_000, -4_010) && !at(10_000, -4_011));
        assert!(at(10_000, -8_010) && !at(10_000, -8_009));
        assert!((0..500).all(|a| hall.has_room_at(standpoint_mm(AgentId(a), &hall))));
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

    /// Zwei Räume nebeneinander, Tür an der gemeinsamen Kante; der zweite
    /// liegt bei `Stairs` ein Stockwerk höher.
    fn edge(kind: EdgeKind) -> (NavPlace, NavPlace, NavPortal) {
        let up = i8::from(kind == EdgeKind::Stairs);
        let a = place(1, [0, 0, 1_000, 1_000], 0, vec![]);
        let b = place(2, [1_000, 0, 5_000, 1_000], up, vec![]);
        let portal = NavPortal {
            portal: 0,
            kind,
            a: a.place,
            b: b.place,
            points: vec![],
            plan_mm: Some([1_000, 500]),
        };
        (a, b, portal)
    }

    /// Anteil nach Länge über das Portal, Seite, Grenzen und Höhe.
    #[test]
    fn leg_point_follows_both_pieces() {
        let (a, b, portal) = edge(EdgeKind::Stairs);
        let agent = AgentId(3);
        let end = standpoint_mm(agent, &b);
        // 500 mm bis zum Portal, dahinter bis zum Standpunkt in `b`.
        let total = u64::from(end[0].abs_diff(500));
        assert_eq!((end[1], end[2]), (3_000, 500));
        let at = |elapsed, cost| leg_point_mm(agent, &a, &b, &portal, elapsed, cost);
        assert_eq!(at(0, total), ([500, 0, 500], false));
        let y = |along: u64| (3_000 * along / total) as i32;
        assert_eq!(at(499, total), ([999, y(499), 500], false));
        assert_eq!(at(500, total), ([1_000, y(500), 500], true));
        assert_eq!(at(700, total), ([1_200, y(700), 500], true));
        assert_eq!(at(total, total), (end, true));
        // Außerhalb begrenzt, auch bei `cost` 0.
        assert_eq!(at(total + 9, total), (end, true));
        assert_eq!(at(1, 0), (end, true));
        assert_eq!(at(0, 0), ([500, 0, 500], false));

        // Ohne Portalposition geradeaus; ohne Länge wechselt die Seite in der
        // Mitte der Zeit.
        let open = NavPortal {
            plan_mm: None,
            ..portal.clone()
        };
        let mid = leg_point_mm(agent, &a, &b, &open, 1, 2);
        assert_eq!(mid, ([500_i32.midpoint(end[0]), 1_500, 500], true));
        let stay = NavPortal {
            plan_mm: Some([500, 500]),
            ..portal
        };
        for (elapsed, beyond) in [(4, false), (5, true)] {
            let (p, side) = leg_point_mm(agent, &a, &a, &stay, elapsed, 10);
            assert_eq!((p, side), ([500, 0, 500], beyond));
        }
    }

    /// Eben zählt die Seite des Portals, auf der Treppe die nähere Kachel
    /// (bei Gleichstand `from`), auch wenn nur eine etwas findet.
    #[test]
    fn leg_point_projects_into_the_right_tile() {
        let point = [900, 1_000, 500];
        // Kachel 1 liegt 400 mm entfernt, Kachel 2 `gap` mm.
        let mesh = |gap: i32| {
            move |tile: TileId, p: [i32; 3]| {
                let off = if tile == TileId(1) { 400 } else { gap };
                (off < 9_000).then_some([p[0], p[1] + off, p[2]])
            }
        };
        let (a, b, door) = edge(EdgeKind::Door);
        for (beyond, tile, off) in [(false, 1, 400), (true, 2, 700)] {
            let got = project_leg_point(&a, &b, &door, (point, beyond), mesh(700));
            assert_eq!(got, Some(([900, 1_000 + off, 500], TileId(tile))));
        }
        assert_eq!(
            project_leg_point(&a, &b, &door, (point, true), mesh(9_000)),
            None
        );

        let (a, b, stairs) = edge(EdgeKind::Stairs);
        for beyond in [false, true] {
            let tile = |from, to, gap| {
                project_leg_point(from, to, &stairs, (point, beyond), mesh(gap))
                    .unwrap()
                    .1
                    .0
            };
            assert_eq!(tile(&a, &b, 399), 2);
            assert_eq!(tile(&a, &b, 400), 1);
            assert_eq!(tile(&b, &a, 400), 2);
            assert_eq!(tile(&b, &a, 401), 1);
            assert_eq!(tile(&a, &b, 9_000), 1);
        }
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
            plan_mm: None,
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
