//! Zufriedenheit der Mieter, Mietminderung und Auszüge aus Unzufriedenheit im
//! Report, dazu die Erwartung „Mietminderung“ (Issue #56, Notiz 0047).
//!
//! Alles liest am Tagesende den gehashten Zustand (`Satisfaction`, `Contracts`,
//! `Defects`), nie die Teilfaktoren oder die Mietereignisse.

use crate::{Report, Violation, clock};
use city_content::{Expectation, Registry};
use city_core::{Money, ObjectId, SimTime};
use city_sim::maintenance::{Defect, Defects};
use city_sim::{Contract, ContractStatus, Contracts, EndCause, SimWorld};
use serde::Serialize;
use std::collections::BTreeMap;

/// Kalendertage je Fälligkeit.
const CHARGED_DAYS: u64 = 7;
/// Tage nach dem Meldetag ohne Minderung: Der Meldetag ist Tag 1, gemindert wird
/// ab Tag 3.
const FREE_DAYS_AFTER_REPORT: u64 = 2;

/// Zufriedenheit und ihre Folgen an einem Spieltag. Werte in Tausendsteln eines
/// Punkts (0–100), Stand am Tagesende; sie ändern sich nur einmal am Tag. Der
/// Schlüssel ist `<viertel>/<wohnung>`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SatisfactionMetrics {
    /// Jeder laufende Vertrag (`zufriedenheit`). Einer ohne Bewertung fehlt, das
    /// ist er bis zum ersten Morgen nach seinem Beginn.
    pub tenants: BTreeMap<String, u32>,
    /// Mittel, abgerundet, und Minimum über `tenants` (`zufriedenheit_mittel`,
    /// `zufriedenheit_min`); `None` ohne Verträge.
    pub mean_milli: Option<u32>,
    pub min_milli: Option<u32>,
    /// Belastungen des Tages mit Minderung (`mietminderungen`) und ihre Summe
    /// (`mietminderung_cent`).
    pub reductions: u64,
    pub reduction: Money,
    /// Kündigungen durch Mieter an diesem Tag (`kuendigungen_mieter`). Die des
    /// Vermieters zählt `RentMetrics::terminations`.
    pub notices: u64,
    /// Auszüge nach einer solchen Kündigung (`auszuege_mieter`).
    pub move_outs: u64,
}

impl SatisfactionMetrics {
    /// Kennzahlen des Tages `day` (0-basiert) am Tagesende.
    pub(crate) fn of(sim: &SimWorld, day: u64) -> Self {
        let contracts = sim.contracts();
        let values = &sim.satisfaction().0;
        let tenants: BTreeMap<String, u32> = contracts
            .active
            .values()
            .filter_map(|c| Some((c.unit.0.clone(), values.get(&c.id)?.value_milli)))
            .collect();
        let reductions: Vec<Money> = charged_on(contracts, day)
            .filter_map(|c| Some(c.last_charge?.reduction))
            .filter(|reduction| reduction.is_positive())
            .collect();
        let gave_notice = |c: &&Contract| matches!(c.status, ContractStatus::NoticeByTenant { at, .. } if at.day() == day);
        let moved_out = |c: &&Contract| matches!(c.ended, Some((at, EndCause::TenantNotice)) if at.day() == day);
        Self {
            mean_milli: mean(tenants.values().copied()),
            min_milli: tenants.values().copied().min(),
            tenants,
            reductions: reductions.len() as u64,
            reduction: reductions.iter().sum(),
            notices: all(contracts).filter(gave_notice).count() as u64,
            move_outs: all(contracts).filter(moved_out).count() as u64,
        }
    }

    /// CSV-Zeilen (Kennzahl, Schlüssel, Wert).
    pub(crate) fn csv_rows(&self) -> impl Iterator<Item = (&'static str, &str, String)> {
        let tenants = self.tenants.iter();
        let tenants = tenants.map(|(unit, &v)| ("zufriedenheit", unit.as_str(), points(v)));
        let total = |metric, milli: Option<u32>| milli.map(|v| (metric, "", points(v)));
        tenants
            .chain(total("zufriedenheit_mittel", self.mean_milli))
            .chain(total("zufriedenheit_min", self.min_milli))
            .chain([
                ("mietminderungen", "", self.reductions.to_string()),
                ("mietminderung_cent", "", self.reduction.cents().to_string()),
                ("kuendigungen_mieter", "", self.notices.to_string()),
                ("auszuege_mieter", "", self.move_outs.to_string()),
            ])
    }
}

/// Abgerundetes Mittel.
fn mean(values: impl Iterator<Item = u32>) -> Option<u32> {
    let (sum, n) = values.fold((0, 0), |(sum, n), v| (sum + u64::from(v), n + 1));
    sum.checked_div(n).map(|mean| mean as u32)
}

/// Punkte mit einer Nachkommastelle, abgeschnitten: 24,96 darf nicht als 25,0
/// über der Kündigungsschwelle erscheinen.
fn points(milli: u32) -> String {
    format!("{}.{}", milli / 1_000, milli % 1_000 / 100)
}

/// Zufriedenheit über den ganzen Lauf in einer Zeile: Mittel über alle
/// Vertragstage und der kleinste Wert, bei Gleichstand der früheste. `None` ohne
/// Mietvertrag.
pub fn run_summary(report: &Report) -> Option<String> {
    let values = || {
        let days = report.days.iter();
        days.flat_map(|d| {
            d.satisfaction
                .tenants
                .iter()
                .map(move |(unit, &v)| (v, d.day, unit))
        })
    };
    let mean = mean(values().map(|(v, ..)| v))?;
    let (lowest, day, unit) = values().min()?;
    Some(format!(
        "Zufriedenheit der Mieter: im Mittel {}, kleinster Wert {} (`{unit}`, Tag {day})",
        points(mean),
        points(lowest)
    ))
}

/// Alle Verträge, erst laufende, dann beendete.
fn all(contracts: &Contracts) -> impl Iterator<Item = &Contract> {
    contracts.active.values().chain(contracts.ended.values())
}

/// Verträge, deren letzte Belastung am Tag `day` (0-basiert) lag, auch wenn sie
/// seitdem endeten.
fn charged_on(contracts: &Contracts, day: u64) -> impl Iterator<Item = &Contract> {
    all(contracts).filter(move |c| c.last_charge.is_some_and(|charge| charge.due.day() == day))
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
        let expected = charge.cold.fraction(percent_sum, 100 * CHARGED_DAYS as i64);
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
