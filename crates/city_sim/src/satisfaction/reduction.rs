//! Mietminderung (Notiz 0047): Summe der Tagessätze in den sieben Kalendertagen
//! vor der Fälligkeit, daraus einmal gerundet ein Betrag.
//!
//! Ein Kalendertag zählt für einen gemeldeten Mangel an einem Pflichtobjekt ab
//! dem Tag `from_day` (der Meldetag ist Tag 1), solange der Mangel am Ende des
//! Tages noch besteht. Der Tag der Behebung zählt also nicht. Bei mehreren
//! Mängeln gilt je Tag der höchste Satz, keine Summe.

use super::{RequiredObjects, SatisfactionRules};
use crate::maintenance::{DefectId, Defects};
use crate::rent::Contract;
use bevy_ecs::prelude::*;
use city_core::{Money, SimTime};
use std::cmp::Reverse;
use std::ops::Range;

/// Kalendertage je Fälligkeit.
const WINDOW_DAYS: u64 = 7;

/// Minderung der Kaltmiete von `contract` zur Fälligkeit `now`. Liest nur.
///
/// Das Fenster hängt nur am Datum und endet vor dem Fälligkeitstag. Der
/// Wohnkostenanteil und die Belastung danach sehen deshalb denselben Betrag, und
/// über Fälligkeiten im Wochenabstand zählt jeder Tag genau einmal.
pub(crate) fn reduction(world: &World, contract: &Contract, now: SimTime) -> Money {
    let required = &world.resource::<RequiredObjects>().0;
    let defects = world
        .resource::<Defects>()
        .of_unit(&contract.unit)
        .filter_map(|d| {
            let percent = *required.get(&d.type_id)?;
            let reported = d.report.as_ref()?.reported_at.day();
            Some((percent, reported, d.fixed_at.map(|at| at.day())))
        });
    let from_day = world.resource::<SatisfactionRules>().reduction_from_day;
    let percent_days = reduced_percent_days(defects, window(contract, now), from_day);
    // Einmal runden: Sieben gerundete Tage ergäben 57,61 € statt 57,60 €.
    contract
        .cold_rent
        .fraction(percent_days, 100 * WINDOW_DAYS as i64)
}

/// Mangel, dessentwegen `contract` zur Fälligkeit `now` gemindert wird, und sein Objekttyp: unter
/// denen, die im Fenster zählen, der mit dem höchsten Satz, bei Gleichstand der älteste.
pub(crate) fn cause(
    world: &World,
    contract: &Contract,
    now: SimTime,
) -> Option<(DefectId, String)> {
    let window = window(contract, now);
    let required = &world.resource::<RequiredObjects>().0;
    let from_day = world.resource::<SatisfactionRules>().reduction_from_day;
    let defects = world.resource::<Defects>().of_unit(&contract.unit);
    defects
        .filter_map(|d| {
            let percent = *required.get(&d.type_id)?;
            let reported = d.report.as_ref()?.reported_at.day();
            let one = (percent, reported, d.fixed_at.map(|at| at.day()));
            let counts = reduced_percent_days([one].into_iter(), window.clone(), from_day) > 0;
            counts.then_some((percent, d))
        })
        .max_by_key(|&(percent, d)| (percent, Reverse(d.id)))
        .map(|(_, d)| (d.id, d.type_id.clone()))
}

/// Die Kalendertage, die zur Fälligkeit `now` zählen.
fn window(contract: &Contract, now: SimTime) -> Range<u64> {
    let today = now.day();
    today.saturating_sub(WINDOW_DAYS).max(contract.start.day())..today
}

/// Summe der Tagessätze in Prozent über die Kalendertage in `window`. Je Defekt
/// (Satz in Prozent, Meldetag, Behebungstag).
fn reduced_percent_days(
    defects: impl Iterator<Item = (u32, u64, Option<u64>)>,
    window: Range<u64>,
    from_day: u32,
) -> i64 {
    let wait = u64::from(from_day.saturating_sub(1));
    let defects: Vec<_> = defects.collect();
    window
        .map(|day| {
            defects
                .iter()
                .filter(|(_, reported, fixed)| {
                    day >= reported + wait && fixed.is_none_or(|fixed| day < fixed)
                })
                .map(|&(percent, ..)| i64::from(percent))
                .max()
                .unwrap_or(0)
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn days(defects: &[(u32, u64, Option<u64>)], window: Range<u64>) -> i64 {
        reduced_percent_days(defects.iter().copied(), window, 3)
    }

    /// Gezählt wird ab zwei Tagen nach der Meldung bis zum Tag vor der Behebung;
    /// je Tag gilt der höchste Satz.
    #[test]
    fn percent_days_take_the_highest_rate_per_day() {
        assert_eq!(days(&[], 0..7), 0);
        assert_eq!(days(&[(40, 0, None)], 0..0), 0);
        assert_eq!(days(&[(40, 0, None)], 0..7), 5 * 40);
        assert_eq!(days(&[(40, 0, Some(3))], 0..7), 40);
        assert_eq!(days(&[(40, 0, Some(2))], 0..7), 0);
        // Hahn ab Tag 9, Heizung nur an Tag 11 und 12: 5 × 20 + 2 × 20.
        let (faucet, radiator) = ((20, 7, None), (40, 9, Some(13)));
        for defects in [[faucet, radiator], [radiator, faucet]] {
            assert_eq!(days(&defects, 7..14), 140);
        }
        // Ohne Wartezeit zählt der Meldetag.
        let from_first = reduced_percent_days([(20, 4, None)].into_iter(), 0..7, 1);
        assert_eq!(from_first, 3 * 20);
    }
}
