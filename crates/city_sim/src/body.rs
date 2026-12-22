//! Körper eines Agenten in LOD 0 und die Mathematik seiner Wege (Issue #119).
//!
//! In LOD 0 hat ein Agent zusätzlich zu `Location` einen [`Body`]: eine Lage
//! in ganzen Millimetern und den Weg ([`LegPath`]), den er gerade geht. Die
//! Simulation rechnet weiter mit `leg_arrival`; der Körper folgt ihr nur und
//! verändert sie nie.
//!
//! Der Körper geht in den Zustands-Hash ein. Deshalb ist hier alles
//! ganzzahlig. Gleitkomma kommt nur im Transport zum `NavBackend` vor
//! ([`mm_to_world`], [`world_to_mm`]); der Hin- und Rückweg ist bis
//! ±[`MAX_COORD_MM`] verlustfrei.

use crate::determinism::StateHasher;
use bevy_ecs::prelude::*;
use city_core::{SimTime, Vec3};
use city_nav::TileId;

/// Höchsttempo eines Wegs in mm je Tick (2,88 m/s in der Ansicht bei 1×).
pub const MAX_MM_PER_TICK: u64 = 120;

/// Mindesttempo eines Wegs in mm je Tick (0,768 m/s in der Ansicht bei 1×).
pub const MIN_MM_PER_TICK: u64 = 32;

/// Größter Betrag einer Koordinate. Bis hierhin (|x| < 8192 m) liegen
/// benachbarte `f32`-Meter höchstens 0,49 mm auseinander, der Transport zum
/// `NavBackend` verliert also keinen Millimeter.
pub const MAX_COORD_MM: i32 = 8_191_999;

/// Lage und Bewegung eines Agenten mit `LodLevel::Full`. Andere Agenten haben
/// diese Komponente nicht.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Body {
    /// Fußpunkt in Weltkoordinaten (mm), gültig zur Zeit des letzten
    /// [`settle_body`](Body::settle_body).
    pub pos_mm: [i32; 3],
    /// Blickrichtung in Hundertstelgrad. Behält unterwegs den letzten Wert
    /// und ändert sich nur an einem Slot.
    pub yaw_cdeg: i32,
    /// Kachel, in der der Körper steht, auch nach dem Ende des Wegs. Auf
    /// einem festen Stück (Treppenlauf, Slot-Endstück) die zuletzt
    /// durchlaufene.
    pub tile: Option<TileId>,
    /// Slot, auf dessen Punkt der Körper steht (Index in die Slots der
    /// Nav-Geometrie). Gesetzt nur, wenn ein Weg mit `end_slot` abläuft,
    /// gelöscht nur von [`start_leg`](Body::start_leg): Slot-Punkte sind oft
    /// nicht begehbar, die nächste Abfahrt muss das wissen. Auch
    /// [`relocate`](Body::relocate) löscht ihn.
    pub at_slot: Option<u32>,
    /// Laufender Weg; `None`, wenn der Körper steht.
    pub leg: Option<LegPath>,
}

impl Body {
    /// Stehender Körper ohne Slot.
    pub const fn standing(pos_mm: [i32; 3], yaw_cdeg: i32, tile: Option<TileId>) -> Self {
        Self {
            pos_mm,
            yaw_cdeg,
            tile,
            at_slot: None,
            leg: None,
        }
    }

    /// Wendet den laufenden Weg bis `now` an. Einzige Stelle, die `pos_mm`
    /// und `tile` aus `leg` setzt. Ab `arrive` gilt das Ende des Wegs: letzter
    /// Punkt, `end_tile`, `end_slot` und der Yaw dieses Slots aus `slot_yaw`;
    /// danach ist `leg` leer. Zweimal bei gleichem `now` ergibt dasselbe.
    pub fn settle_body(&mut self, now: SimTime, slot_yaw: impl FnOnce(u32) -> Option<i32>) {
        let Some(leg) = &self.leg else {
            return;
        };
        self.pos_mm = leg.position(now);
        if now < leg.arrive {
            if let Some(tile) = leg.last_tile(now) {
                self.tile = Some(tile);
            }
            return;
        }
        self.tile = leg.end_tile;
        self.at_slot = leg.end_slot;
        if let Some(yaw) = leg.end_slot.and_then(slot_yaw) {
            self.yaw_cdeg = yaw;
        }
        self.leg = None;
    }

    /// Setzt den Körper ohne Weg um: Ankunft nach einer Kante ohne Körperweg
    /// (Tram) oder ein Abgleich mit dem Ort der Simulation. Außer
    /// [`settle_body`](Body::settle_body) die einzige Stelle, die `pos_mm`
    /// ändert.
    pub fn relocate(&mut self, pos_mm: [i32; 3], tile: Option<TileId>) {
        self.pos_mm = pos_mm;
        self.tile = tile;
        self.at_slot = None;
        self.leg = None;
    }

    /// Setzt einen neuen Weg ein. Der alte muss vorher mit
    /// [`settle_body`](Body::settle_body) angewendet sein, und der neue
    /// beginnt am Körper: Der Körper springt nie.
    pub fn start_leg(&mut self, leg: LegPath) {
        debug_assert_eq!(leg.points_mm.first(), Some(&self.pos_mm));
        self.at_slot = None;
        self.leg = Some(leg);
    }

    fn hash_into(&self, h: &mut StateHasher) {
        write_point(h, self.pos_mm);
        write_i32(h, self.yaw_cdeg);
        write_option(h, self.tile.map(|t| t.0));
        write_option(h, self.at_slot);
        match &self.leg {
            Some(leg) => {
                h.write_u64(1);
                leg.hash_into(h);
            }
            None => h.write_u64(0),
        }
    }
}

/// Weg eines Körpers: ein Streckenzug, gleichmäßig durchlaufen von `depart`
/// bis `arrive`. Entsteht nur über [`LegPath::new`]; dessen Zusagen (mindestens
/// zwei Punkte, `arrive > depart`, passende Listenlängen) gelten für alle
/// Methoden.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegPath {
    pub depart: SimTime,
    /// Ankunft des Körpers, immer nach `depart`. Kann nach der Klemme
    /// ([`clamp_speed`](LegPath::clamp_speed)) von `leg_arrival` der
    /// Simulation abweichen.
    pub arrive: SimTime,
    /// Streckenzug, mindestens zwei Punkte. Gleiche Punkte hintereinander
    /// sind erlaubt.
    pub points_mm: Vec<[i32; 3]>,
    /// Länge vom Start bis zu jedem Punkt; der erste Wert ist 0.
    pub cum_len_mm: Vec<u64>,
    /// Kachel je Segment (`tiles[i]` gehört zu Punkt `i` → `i + 1`); `None`
    /// ist ein festes Stück außerhalb der Netze.
    pub tiles: Vec<Option<TileId>>,
    pub end_tile: Option<TileId>,
    pub end_slot: Option<u32>,
}

impl LegPath {
    /// Weg über `points_mm`, der `ticks` dauert (mindestens einen). `tiles`
    /// nennt die Kachel je Segment. Ein einzelner Punkt wird doppelt geführt;
    /// der Körper wartet dort.
    ///
    /// # Panics
    ///
    /// Ohne Punkt oder wenn `tiles` nicht zu den Punkten passt.
    pub fn new(
        depart: SimTime,
        ticks: u64,
        mut points_mm: Vec<[i32; 3]>,
        mut tiles: Vec<Option<TileId>>,
        end_tile: Option<TileId>,
        end_slot: Option<u32>,
    ) -> Self {
        assert_eq!(
            points_mm.len(),
            tiles.len() + 1,
            "ein Weg hat einen Punkt mehr als Segmente"
        );
        debug_assert!(
            points_mm
                .iter()
                .flatten()
                .all(|c| c.unsigned_abs() <= MAX_COORD_MM.unsigned_abs()),
            "Koordinate außerhalb von ±{MAX_COORD_MM} mm"
        );
        if tiles.is_empty() {
            points_mm.push(points_mm[0]);
            tiles.push(end_tile);
        }
        let mut cum_len_mm = Vec::with_capacity(points_mm.len());
        let mut total = 0;
        cum_len_mm.push(total);
        for pair in points_mm.windows(2) {
            total += segment_len_mm(pair[0], pair[1]);
            cum_len_mm.push(total);
        }
        Self {
            depart,
            arrive: depart + ticks.max(1),
            points_mm,
            cum_len_mm,
            tiles,
            end_tile,
            end_slot,
        }
    }

    /// Länge des ganzen Wegs in mm.
    pub fn total_mm(&self) -> u64 {
        self.cum_len_mm.last().copied().unwrap_or(0)
    }

    /// Tempo-Klemme: verschiebt `arrive`, bis das Tempo zwischen
    /// [`MIN_MM_PER_TICK`] und [`MAX_MM_PER_TICK`] liegt ([`clamp_ticks`]).
    /// `true`, wenn sich `arrive` geändert hat. Nur für Wege einer Kante;
    /// Innenwege laufen mit Nenntempo.
    pub fn clamp_speed(&mut self) -> bool {
        let arrive = self.depart + clamp_ticks(self.total_mm(), self.arrive - self.depart);
        let changed = arrive != self.arrive;
        self.arrive = arrive;
        changed
    }

    /// Punkt des Wegs zur Zeit `now`: vor `depart` der Anfang, ab `arrive`
    /// genau der letzte Punkt.
    pub fn position(&self, now: SimTime) -> [i32; 3] {
        let Progress::Segment {
            index: i,
            offset_mm,
        } = self.progress(now)
        else {
            return self.points_mm[self.points_mm.len() - 1];
        };
        let (a, b) = (self.points_mm[i], self.points_mm[i + 1]);
        let len = self.cum_len_mm[i + 1] - self.cum_len_mm[i];
        std::array::from_fn(|k| lerp(a[k], b[k], offset_mm, len))
    }

    /// Kachel, die der Weg bis `now` zuletzt durchlaufen hat. `None`, solange
    /// er nur über feste Stücke ging.
    fn last_tile(&self, now: SimTime) -> Option<TileId> {
        let i = match self.progress(now) {
            Progress::End => self.tiles.len() - 1,
            Progress::Segment { index, .. } => index,
        };
        self.tiles[..=i].iter().rev().find_map(|t| *t)
    }

    fn progress(&self, now: SimTime) -> Progress {
        let duration = self.arrive - self.depart;
        let elapsed = now.ticks().saturating_sub(self.depart.ticks());
        let total = self.total_mm();
        if total == 0 || elapsed >= duration {
            return Progress::End;
        }
        // u128: Länge mal Ticks läuft auch bei langen Wegen nicht über. Das
        // Ergebnis ist kleiner als `total`, weil `elapsed < duration`.
        let s = (u128::from(total) * u128::from(elapsed) / u128::from(duration)) as u64;
        // Letzter Punkt mit `cum_len ≤ s`. Segmente der Länge 0 liegen damit
        // immer hinter dem Körper, das gefundene hat eine Länge.
        let index = self.cum_len_mm.partition_point(|&c| c <= s) - 1;
        Progress::Segment {
            index,
            offset_mm: s - self.cum_len_mm[index],
        }
    }

    fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.depart.ticks());
        h.write_u64(self.arrive.ticks());
        // Die Punktanzahl legt auch die Länge der beiden anderen Listen fest.
        h.write_u64(self.points_mm.len() as u64);
        for &p in &self.points_mm {
            write_point(h, p);
        }
        for &c in &self.cum_len_mm {
            h.write_u64(c);
        }
        for t in &self.tiles {
            write_option(h, t.map(|t| t.0));
        }
        write_option(h, self.end_tile.map(|t| t.0));
        write_option(h, self.end_slot);
    }
}

/// Stelle auf dem Streckenzug.
enum Progress {
    /// Zwischen Punkt `index` und `index + 1`, `offset_mm` nach dem ersten;
    /// kleiner als die Länge des Segments.
    Segment { index: usize, offset_mm: u64 },
    /// Am letzten Punkt (Zeit abgelaufen oder Weg ohne Länge).
    End,
}

/// Tempo-Klemme: Ticks für einen Weg von `total_mm`, den die Simulation in
/// `sim_ticks` rechnet. Das Ergebnis ist mindestens 1 und hält
/// [`MAX_MM_PER_TICK`] immer ein, [`MIN_MM_PER_TICK`] ab 32 mm Länge (ein
/// kürzerer Weg dauert genau einen Tick).
pub fn clamp_ticks(total_mm: u64, sim_ticks: u64) -> u64 {
    let lo = total_mm.div_ceil(MAX_MM_PER_TICK).max(1);
    let hi = (total_mm / MIN_MM_PER_TICK).max(lo);
    sim_ticks.clamp(lo, hi)
}

/// Punkt in mm → Meter für das `NavBackend`. Verlustfrei umkehrbar bis
/// ±[`MAX_COORD_MM`].
pub fn mm_to_world(p: [i32; 3]) -> Vec3 {
    let [x, y, z] = p.map(|c| c as f32 / 1000.0);
    Vec3::new(x, y, z)
}

/// Punkt des `NavBackend` in Metern → mm, kaufmännisch gerundet.
pub fn world_to_mm(p: Vec3) -> [i32; 3] {
    [p.x, p.y, p.z].map(|c| (f64::from(c) * 1000.0).round() as i32)
}

/// Schreibt den Körper eines Agenten in den Hash. Ohne Körper wird **nichts**
/// geschrieben, auch keine Marke: Läufe ohne LOD 0 behalten ihren Hash.
pub(crate) fn hash_body(h: &mut StateHasher, body: Option<&Body>) {
    if let Some(body) = body {
        h.write_u64(1);
        body.hash_into(h);
    }
}

/// Länge einer Strecke, abgerundet. Null genau dann, wenn die Punkte gleich
/// sind. Mit Koordinaten bis ±[`MAX_COORD_MM`] passt die Summe der Quadrate
/// weit in `u64`.
fn segment_len_mm(a: [i32; 3], b: [i32; 3]) -> u64 {
    (0..3)
        .map(|k| u64::from(a[k].abs_diff(b[k])).pow(2))
        .sum::<u64>()
        .isqrt()
}

/// `a + (b − a) × offset / len`, zu −∞ gerundet, damit die Rundung auf beiden
/// Seiten des Ursprungs gleich ist. Verlangt `offset < len`.
fn lerp(a: i32, b: i32, offset: u64, len: u64) -> i32 {
    let delta = i64::from(b) - i64::from(a);
    let step = (delta * offset as i64).div_euclid(len as i64);
    (i64::from(a) + step) as i32
}

fn write_i32(h: &mut StateHasher, v: i32) {
    h.write_u64(i64::from(v) as u64);
}

fn write_point(h: &mut StateHasher, p: [i32; 3]) {
    for c in p {
        write_i32(h, c);
    }
}

fn write_option(h: &mut StateHasher, v: Option<u32>) {
    match v {
        Some(v) => {
            h.write_u64(1);
            h.write_u64(u64::from(v));
        }
        None => h.write_u64(0),
    }
}

#[cfg(test)]
mod tests;
