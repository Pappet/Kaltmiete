//! Verkürzter Spielkalender: Woche 7 Tage, Jahreszeit 14 Tage, Jahr 56 Tage.
//!
//! Die Werte hier sind Vorgaben; Feiertage und Wetter kommen später aus
//! `content/calendar.ron` (über `city_content`).

use serde::{Deserialize, Serialize};

pub const DAYS_PER_WEEK: u64 = 7;
pub const DAYS_PER_SEASON: u64 = 14;
pub const SEASONS_PER_YEAR: u64 = 4;
pub const DAYS_PER_YEAR: u64 = DAYS_PER_SEASON * SEASONS_PER_YEAR;

/// Wochentag. Spieltag 0 ist ein Montag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Weekday {
    pub const ALL: [Weekday; 7] = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ];

    pub fn from_day_index(day: u64) -> Self {
        Self::ALL[(day % DAYS_PER_WEEK) as usize]
    }
}

/// Jahreszeit. Das Spieljahr beginnt im Frühling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

impl Season {
    pub const ALL: [Season; 4] = [
        Season::Spring,
        Season::Summer,
        Season::Autumn,
        Season::Winter,
    ];

    pub fn from_day_index(day: u64) -> Self {
        Self::ALL[((day / DAYS_PER_SEASON) % SEASONS_PER_YEAR) as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn year_has_56_days() {
        assert_eq!(DAYS_PER_YEAR, 56);
        assert_eq!(Season::from_day_index(55), Season::Winter);
        assert_eq!(Season::from_day_index(56), Season::Spring);
    }
}
