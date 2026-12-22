//! Spielzeit. Ein Tick dauert immer genau 0,5 Spielsekunden; der Zeitfaktor
//! bestimmt nur, wie viele Ticks pro Echtsekunde gerechnet werden.

use crate::calendar::{DAYS_PER_SEASON, DAYS_PER_WEEK, Season, Weekday};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::{Add, Sub};

/// Spielzeit in Ticks (halbe Spielsekunden) seit Spielbeginn.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct SimTime(pub u64);

impl SimTime {
    pub const TICKS_PER_SECOND: u64 = 2;
    pub const TICKS_PER_MINUTE: u64 = 60 * Self::TICKS_PER_SECOND;
    pub const TICKS_PER_HOUR: u64 = 60 * Self::TICKS_PER_MINUTE;
    pub const TICKS_PER_DAY: u64 = 24 * Self::TICKS_PER_HOUR;
    pub const TICKS_PER_WEEK: u64 = DAYS_PER_WEEK * Self::TICKS_PER_DAY;

    /// Takt für Bedürfnisse, Status-Effekte und Raumklima (5 Spielminuten).
    pub const NEEDS_PERIOD: u64 = 5 * Self::TICKS_PER_MINUTE;
    /// Takt für Agenten in LOD 1.
    pub const LOD1_PERIOD: u64 = 40;

    pub const ZERO: Self = Self(0);

    pub const fn from_ticks(ticks: u64) -> Self {
        Self(ticks)
    }

    /// Zeitpunkt `day` (ab 0) um `hour:minute`.
    pub const fn at(day: u64, hour: u64, minute: u64) -> Self {
        Self(
            day * Self::TICKS_PER_DAY
                + hour * Self::TICKS_PER_HOUR
                + minute * Self::TICKS_PER_MINUTE,
        )
    }

    /// Liest `"2 04:00"` oder `"2 04:00:30"`: Spieltag ab 1 wie in der Anzeige,
    /// dann die Uhrzeit. Minuten und Sekunden brauchen zwei Ziffern, damit
    /// `"2 4:5"` nicht still zu 04:05 wird.
    pub fn parse_day_clock(text: &str) -> Option<Self> {
        let (day, clock) = text.trim().split_once(' ')?;
        // `parse` allein nähme auch ein Vorzeichen an.
        let number = |text: &str| {
            let digits = text.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| text.parse::<u64>().ok()).flatten()
        };
        let sixtieth = |text: &str| number(text).filter(|&v| text.len() == 2 && v < 60);
        let day = number(day)?.checked_sub(1)?;
        let mut parts = clock.trim_start().split(':');
        let hour = number(parts.next()?).filter(|&v| v < 24)?;
        let minute = sixtieth(parts.next()?)?;
        let second = match parts.next() {
            Some(text) => sixtieth(text)?,
            None => 0,
        };
        if parts.next().is_some() {
            return None;
        }
        let of_day = Self::at(0, hour, minute) + second * Self::TICKS_PER_SECOND;
        day.checked_mul(Self::TICKS_PER_DAY)?
            .checked_add(of_day.0)
            .map(Self)
    }

    pub const fn ticks(self) -> u64 {
        self.0
    }

    /// Spieltag seit Spielbeginn (ab 0).
    pub const fn day(self) -> u64 {
        self.0 / Self::TICKS_PER_DAY
    }

    /// Ticks seit Mitternacht.
    pub const fn tick_of_day(self) -> u64 {
        self.0 % Self::TICKS_PER_DAY
    }

    pub const fn hour(self) -> u64 {
        self.tick_of_day() / Self::TICKS_PER_HOUR
    }

    pub const fn minute(self) -> u64 {
        (self.tick_of_day() % Self::TICKS_PER_HOUR) / Self::TICKS_PER_MINUTE
    }

    pub fn weekday(self) -> Weekday {
        Weekday::from_day_index(self.day())
    }

    pub fn season(self) -> Season {
        Season::from_day_index(self.day())
    }

    /// Spieltag innerhalb der aktuellen Jahreszeit (ab 0).
    pub const fn day_of_season(self) -> u64 {
        self.day() % DAYS_PER_SEASON
    }

    /// Ist dieser Tick an einen absoluten Takt ausgerichtet?
    ///
    /// Periodische Systeme richten sich an absoluten Tick-Nummern aus, nicht
    /// an „seit dem letzten Lauf“. Nur so liefert der Ereignissprung exakt
    /// denselben Zustand wie ein Lauf ohne Sprung.
    pub const fn is_aligned(self, period: u64) -> bool {
        self.0.is_multiple_of(period)
    }

    /// Nächster an `period` ausgerichteter Tick, der strikt nach `self` liegt.
    pub const fn next_aligned(self, period: u64) -> Self {
        Self((self.0 / period + 1) * period)
    }
}

impl Add<u64> for SimTime {
    type Output = SimTime;
    fn add(self, ticks: u64) -> SimTime {
        SimTime(self.0 + ticks)
    }
}

impl Sub for SimTime {
    type Output = u64;
    fn sub(self, other: SimTime) -> u64 {
        self.0 - other.0
    }
}

impl fmt::Display for SimTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Tag {} ({:?}, {:?}) {:02}:{:02}",
            self.day() + 1,
            self.weekday(),
            self.season(),
            self.hour(),
            self.minute()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn day_has_172800_ticks() {
        assert_eq!(SimTime::TICKS_PER_DAY, 172_800);
    }

    #[test]
    fn clock_fields() {
        let t = SimTime::at(8, 14, 35);
        assert_eq!(t.day(), 8);
        assert_eq!(t.hour(), 14);
        assert_eq!(t.minute(), 35);
        assert_eq!(t.weekday(), Weekday::Tuesday);
        assert_eq!(t.season(), Season::Spring);
    }

    #[test]
    fn parse_day_clock_reads_day_from_one() {
        let parse = SimTime::parse_day_clock;
        assert_eq!(parse("1 00:00"), Some(SimTime::ZERO));
        assert_eq!(parse("2 04:00"), Some(SimTime::at(1, 4, 0)));
        assert_eq!(parse("2 4:00"), Some(SimTime::at(1, 4, 0)));
        assert_eq!(parse(" 2  04:00:30 "), Some(SimTime::at(1, 4, 0) + 60));
        assert_eq!(
            parse("15 23:59:59"),
            Some(SimTime::at(15, 0, 0)).map(|t| SimTime(t.0 - 2))
        );
        for bad in [
            "",
            "2",
            "04:00",
            "0 04:00",
            "-1 04:00",
            "2 4",
            "2 24:00",
            "2 04:60",
            "2 04:00:60",
            "2 04:00:",
            "2 04:00:00:00",
            "2 04:00 Uhr",
            "2 4:5",
            "2 04:000",
            "2 04:00:5",
            "+2 04:00",
            "2 +4:00",
            "2 04:+5",
            "2 04:00:+5",
            "zwei 04:00",
            "18446744073709551615 04:00",
        ] {
            assert_eq!(parse(bad), None, "`{bad}`");
        }
    }

    #[test]
    fn needs_period_is_600_ticks() {
        assert_eq!(SimTime::NEEDS_PERIOD, 600);
    }

    proptest! {
        #[test]
        fn next_aligned_is_aligned_and_strictly_later(t in 0u64..10_000_000, p in 1u64..200_000) {
            let n = SimTime(t).next_aligned(p);
            prop_assert!(n.is_aligned(p));
            prop_assert!(n > SimTime(t));
            prop_assert!(n.0 - t <= p);
        }
    }
}
