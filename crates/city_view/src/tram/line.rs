//! Fahrplan und Bewegung der Tram: reine Funktionen der Spielzeit.
//!
//! Alle [`GRID`] Ticks liegt ein möglicher Halt. Ob dort eine Tram hält, sagen der Fahrplan aus
//! dem Content ([`Line::scheduled`]) und die Fahrgäste ([`super::riders`]). Von der Einfahrt bis
//! zur Ausfahrt vergeht weniger als [`GRID`]: Nie sind zwei zugleich da.
//!
//! Strecken in Metern der Welt, x nach Osten. Zeiten in Ticks der Darstellung
//! ([`city_scene::scene_time`]).

use city_content::{Service, Tram};
use city_core::{PlaceId, SimTime};
use city_graybox::coords::mm_to_meters;

/// Abstand zweier möglicher Halte: 5 Spielminuten.
pub const GRID: u64 = 5 * SimTime::TICKS_PER_MINUTE;
/// So lange steht sie: 6 s bei 1×.
pub const DWELL: f64 = 180.0;
/// Reisetempo (Meter je Tick), bei 1× 9 m/s.
const CRUISE: f64 = 0.3;
/// Anfahren und Bremsen (Meter je Tick²), bei 1× knapp 2 m/s².
const ACCEL: f64 = 0.0022;

/// Strecke und Fahrplan, aus dem Content.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Haltestelle.
    pub stop: PlaceId,
    /// Gleismitte (z der Welt).
    pub z: f32,
    /// Wagenmitte am Halt (x der Welt).
    pub halt: f32,
    /// Strecke bis zum Halt und danach.
    before: f64,
    after: f64,
    /// Mitte der Türen vor der Wagenmitte.
    pub doors: Vec<f32>,
    /// Übergang am Bordstein (x, z).
    pub curb: [f32; 2],
    /// Vorderkanten der Durchfahrten (x), West und Ost.
    pub gates: [f32; 2],
    timetable: Vec<Service>,
}

impl Line {
    pub fn new(tram: &Tram, stop: PlaceId) -> Self {
        let meters = |mm: i32| f64::from(mm) / 1_000.0;
        Self {
            stop,
            z: mm_to_meters(tram.y_mm),
            halt: mm_to_meters(tram.halt_mm),
            before: meters(tram.halt_mm - tram.from_mm),
            after: meters(tram.to_mm - tram.halt_mm),
            doors: tram.doors.iter().copied().map(mm_to_meters).collect(),
            curb: tram.curb.map(mm_to_meters),
            gates: [tram.gate.west_mm, tram.gate.east_mm].map(mm_to_meters),
            timetable: tram.timetable.clone(),
        }
    }

    /// Dauer der Einfahrt bis zum Stehen.
    pub fn arriving(&self) -> f64 {
        duration(self.before)
    }

    /// Vom Halten bis zum Verschwinden.
    pub fn leaving(&self) -> f64 {
        DWELL + duration(self.after)
    }

    /// Wagenmitte `since` Ticks nach dem Anhalten; `None`, solange sie nicht da ist.
    pub fn center(&self, since: f64) -> Option<f32> {
        if since < -self.arriving() || since > self.leaving() {
            return None;
        }
        let way = if since < 0.0 {
            -travelled(-since).min(self.before)
        } else {
            travelled((since - DWELL).max(0.0)).min(self.after)
        };
        Some(self.halt + way as f32)
    }

    /// Fährt sie laut Fahrplan auch ohne Fahrgäste? `slot` zählt die möglichen Halte seit
    /// Spielbeginn.
    pub fn scheduled(&self, slot: u64) -> bool {
        let minute = (slot * 5 % (24 * 60)) as u16;
        let now = |s: &&Service| (s.span()[0]..s.span()[1]).contains(&minute);
        let service = self.timetable.iter().find(now);
        service.is_some_and(|s| (minute - s.span()[0]).is_multiple_of(s.every))
    }

    /// Der Halt, dessen Fahrt zur Zeit `t` auf der Straße sein kann.
    pub fn slot_at(&self, t: f64) -> Option<u64> {
        let slot = ((t + self.arriving()) / GRID as f64).floor();
        (slot >= 0.0).then_some(slot as u64)
    }
}

/// Zeitpunkt des Anhaltens.
pub fn halt_at(slot: u64) -> f64 {
    (slot * GRID) as f64
}

/// Strecke `ticks` nach dem Anfahren.
fn travelled(ticks: f64) -> f64 {
    let speeding = CRUISE / ACCEL;
    if ticks < speeding {
        ACCEL * ticks * ticks / 2.0
    } else {
        CRUISE * (ticks - speeding / 2.0)
    }
}

/// Umkehrung von [`travelled`].
fn duration(way: f64) -> f64 {
    let speeding = CRUISE / ACCEL;
    let way = way.max(0.0);
    if way < travelled(speeding) {
        (2.0 * way / ACCEL).sqrt()
    } else {
        way / CRUISE + speeding / 2.0
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::walk_tests::registry;

    pub(crate) fn mini_line() -> Line {
        let registry = registry();
        let tram = &registry.decor.trams["mini"];
        let stop = registry.district_layout("mini").unwrap();
        Line::new(tram, stop.place_id(&tram.stop).unwrap())
    }

    /// Sie fährt nie rückwärts und nie schneller als [`CRUISE`], steht genau [`DWELL`] Ticks am
    /// Halt und ist weg, bevor die nächste erscheint.
    #[test]
    fn faehrt_ein_haelt_und_faehrt_weiter() {
        let line = mini_line();
        assert!(line.arriving() + line.leaving() < GRID as f64);
        let start = -line.arriving();
        let (mut last, mut speed, mut stands) = (line.center(start).unwrap(), 0.0_f32, 0);
        assert!((f64::from(line.halt - last) - line.before).abs() < 1e-3);
        let steps = ((line.arriving() + line.leaving()) * 4.0) as u32;
        for step in 1..steps {
            let x = line.center(start + f64::from(step) / 4.0).unwrap();
            let way = x - last;
            assert!((-1e-4..=CRUISE as f32 / 4.0 + 1e-4).contains(&way), "{way}");
            // Kein Ruck: Das Tempo ändert sich nur mit der Beschleunigung.
            let first = step == 1;
            assert!(first || (way - speed).abs() < 3e-4, "{speed} → {way}");
            stands += u32::from(x == line.halt);
            (last, speed) = (x, way);
        }
        assert!(
            (DWELL as u32 * 4..DWELL as u32 * 4 + 12).contains(&stands),
            "{stands}"
        );
        assert_eq!(line.center(start - 0.1), None);
        assert_eq!(line.center(line.leaving() + 0.1), None);
    }

    #[test]
    fn strecke_und_dauer_passen_zusammen() {
        for way in [0.0, 3.0, 20.0, 21.0, 60.0] {
            assert!((travelled(duration(way)) - way).abs() < 1e-9, "{way}");
        }
    }

    /// Im Berufsverkehr alle 5 Minuten, sonst selten, nachts gar nicht, jeden Tag gleich.
    #[test]
    fn fahrplan_von_mini() {
        let line = mini_line();
        let at = |hour: u64, minute: u64| line.scheduled((hour * 60 + minute) / 5);
        assert!(at(7, 30) && at(7, 35) && at(16, 20) && at(16, 25));
        assert!(at(12, 0) && !at(12, 5) && !at(2, 0) && !at(3, 20));
        let day = 24 * 12;
        let trips = (0..day).filter(|&s| line.scheduled(s)).count();
        assert!((40..120).contains(&trips), "{trips} Fahrten am Tag");
        assert!((0..day).all(|s| line.scheduled(s) == line.scheduled(s + 3 * day)));
    }
}
