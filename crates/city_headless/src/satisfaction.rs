//! Zufriedenheit der Mieter und Mietminderung im Report, dazu die Erwartung
//! „Mietminderung“ (Issue #56, Notiz 0047).
//!
//! Alles liest am Tagesende den gehashten Zustand (`Satisfaction`, `Contracts`,
//! `Defects`), nie die Teilfaktoren oder die Mietereignisse.

use crate::{Violation, clock};
use city_content::{Expectation, Registry};
use city_core::{ObjectId, SimTime};
use city_sim::maintenance::{Defect, Defects};
use city_sim::{Contract, Contracts};
use std::collections::BTreeMap;

/// Kalendertage je Fälligkeit.
const CHARGED_DAYS: u64 = 7;
/// Tage nach dem Meldetag ohne Minderung: Der Meldetag ist Tag 1, gemindert wird
/// ab Tag 3.
const FREE_DAYS_AFTER_REPORT: u64 = 2;

/// Verträge, deren letzte Belastung am Tag `day` (0-basiert) lag, auch wenn sie
/// seitdem endeten.
fn charged_on(contracts: &Contracts, day: u64) -> impl Iterator<Item = &Contract> {
    let all = contracts.active.values().chain(contracts.ended.values());
    all.filter(move |c| c.last_charge.is_some_and(|charge| charge.due.day() == day))
}

/// Sätze der Erwartung „Mietminderung“ in Prozent der Kaltmiete.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ReductionRates {
    pub heating: u32,
    pub other: u32,
}

impl ReductionRates {
    /// Satz für einen Objekttyp mit den Tags `tags`; `None`, wenn er kein
    /// Pflichtobjekt ist. Die Tags stehen fest hier und nicht aus `balance.ron`,
    /// damit eine geänderte Liste dort auffällt.
    fn of(self, tags: &[String]) -> Option<u32> {
        let rates = tags.iter().filter_map(|tag| match tag.as_str() {
            "heating" => Some(self.heating),
            "water" | "cooking" => Some(self.other),
            _ => None,
        });
        rates.max()
    }
}

/// Erwartung „Mietminderung“ für den Spieltag, der um `end` endet: ein Verstoß
/// je Vertrag, dessen Belastung an diesem Tag nicht genau die Minderung trägt,
/// die sich aus den Mängeln der Wohnung ergibt.
///
/// Rechnet Tag für Tag selbst nach und nutzt absichtlich weder
/// `rent::reduction_for` noch dessen Zählung. Der Stand am Tagesende genügt: Alle
/// gezählten Tage liegen vor dem Fälligkeitstag, was an ihm noch gemeldet oder
/// behoben wird, ändert sie nicht.
pub(crate) fn check_rent_reduction(
    contracts: &Contracts,
    defects: &Defects,
    registry: &Registry,
    object_keys: &BTreeMap<ObjectId, String>,
    rates: ReductionRates,
    end: SimTime,
) -> Vec<Violation> {
    let today = SimTime::from_ticks(end.ticks().saturating_sub(1)).day();
    let mut found = Vec::new();
    for contract in charged_on(contracts, today) {
        let Some(charge) = contract.last_charge else {
            continue;
        };
        // Meldetag, Satz und Mangel jedes gemeldeten Pflichtobjekts.
        let flaws: Vec<(SimTime, u32, &Defect)> = defects
            .of_unit(&contract.unit)
            .filter_map(|d| {
                let percent = rates.of(&registry.objects.get(&d.type_id)?.tags)?;
                Some((d.report.as_ref()?.reported_at, percent, d))
            })
            .collect();
        let counts = |day: u64, reported: SimTime, d: &Defect| {
            day >= reported.day() + FREE_DAYS_AFTER_REPORT
                && d.fixed_at.is_none_or(|fixed| fixed.day() > day)
        };
        let (mut percent_sum, mut reduced_days) = (0, 0);
        let mut causes = vec![false; flaws.len()];
        for back in 1..=CHARGED_DAYS {
            // Vor Tag 0 oder vor dem Vertrag gibt es keinen Tag.
            let Some(day) = today.checked_sub(back) else {
                break;
            };
            if day < contract.start.day() {
                break;
            }
            let mut rate = 0;
            for (cause, &(reported, percent, d)) in causes.iter_mut().zip(&flaws) {
                if counts(day, reported, d) {
                    *cause = true;
                    rate = rate.max(percent);
                }
            }
            percent_sum += i64::from(rate);
            reduced_days += u32::from(rate > 0);
        }
        let expected = charge.cold.ratio(percent_sum, 100 * CHARGED_DAYS as i64);
        if charge.reduction == expected {
            continue;
        }
        let mut reasons = format!(
            "{reduced_days} {}",
            if reduced_days == 1 { "Tag" } else { "Tage" }
        );
        for (_, &(reported, percent, d)) in causes.iter().zip(&flaws).filter(|(cause, _)| **cause) {
            let object = object_keys.get(&d.object).cloned();
            let object = object.unwrap_or_else(|| d.object.to_string());
            let fixed = d.fixed_at.map(|at| format!(", behoben {}", clock(at)));
            reasons += &format!(
                "; `{object}` gemeldet {}, {percent} % ab Tag {}{}",
                clock(reported),
                reported.day() + FREE_DAYS_AFTER_REPORT + 1,
                fixed.unwrap_or_default()
            );
        }
        found.push(Violation {
            day: today + 1,
            at: charge.due,
            agent: None,
            rule: Expectation::RentReduction {
                heating_percent: rates.heating,
                other_percent: rates.other,
            }
            .rule()
            .into(),
            message: format!(
                "`{}`: Fälligkeit {}, Minderung {}, erwartet {expected} ({reasons})",
                contract.unit.0,
                clock(charge.due),
                charge.reduction,
            ),
        });
    }
    found
}

#[cfg(test)]
mod tests;
