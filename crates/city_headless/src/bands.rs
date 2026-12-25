//! Erwartung „Band“ (Issue #58, Notiz 0048): Eine Kennzahl bleibt über den ganzen
//! Lauf zwischen festen Grenzen. Reine Funktionen über die Kennzahlen je Tag;
//! jede liefert je Bruch den Spieltag (1-basiert) und die Meldung.

use city_core::Money;
use std::collections::BTreeMap;

const DAYS_PER_WEEK: usize = 7;

/// Grenzen eines Bands, beide gehören dazu.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Limits {
    pub min: Option<i64>,
    pub max: Option<i64>,
}

impl Limits {
    fn contain(self, value: i64) -> bool {
        self.min.is_none_or(|min| min <= value) && !self.exceeded_by(value)
    }

    fn exceeded_by(self, value: i64) -> bool {
        self.max.is_some_and(|max| max < value)
    }

    fn describe(self, show: impl Fn(i64) -> String) -> String {
        match (self.min.map(&show), self.max.map(&show)) {
            (Some(min), Some(max)) => format!("erlaubt {min} bis {max}"),
            (Some(min), None) => format!("erlaubt mindestens {min}"),
            (None, Some(max)) => format!("erlaubt höchstens {max}"),
            (None, None) => "ohne Grenze".into(),
        }
    }
}

/// Wachstum der Geldmenge je Woche mit dem Tag, an dem die Woche endet.
/// `totals` sind die Stände am Tagesende ab Tag 1. Die erste Woche beginnt mit
/// dem Ende des ersten Zahltags; danach liegt in jeder genau ein Zahltag.
pub(crate) fn weekly_growth(totals: &[Money], first_payment_week: u64) -> Vec<(u64, Money)> {
    let from_first_payday = totals
        .iter()
        .skip(DAYS_PER_WEEK * first_payment_week as usize);
    let paydays: Vec<Money> = from_first_payday.step_by(DAYS_PER_WEEK).copied().collect();
    let weeks = paydays.windows(2).zip(first_payment_week + 1..);
    weeks
        .map(|(pair, week)| (DAYS_PER_WEEK as u64 * week + 1, pair[1] - pair[0]))
        .collect()
}

/// `MoneyGrowthPerWeek`: ein Verstoß je Woche. Ohne ganze Woche in den `days`
/// Tagen des Laufs ist es einer am letzten Tag, sonst wäre das Band leer grün.
pub(crate) fn check_growth(
    weeks: &[(u64, Money)],
    limits: Limits,
    days: u64,
) -> Vec<(u64, String)> {
    if weeks.is_empty() {
        let message = "Geldmenge: keine ganze Woche nach dem ersten Zahltag";
        return vec![(days, message.into())];
    }
    let allowed = limits.describe(|cents| Money(cents).to_string());
    let off = weeks
        .iter()
        .filter(|(_, growth)| !limits.contain(growth.cents()));
    off.map(|&(day, growth)| {
        let sign = if growth.is_positive() { "+" } else { "" };
        (
            day,
            format!("Geldmenge {sign}{growth} in der Woche bis Tag {day}, {allowed}"),
        )
    })
    .collect()
}

/// `Evictions` und `TenantMoveOuts`: Summe der Tageswerte. Ein Verstoß am Tag, an
/// dem sie über `max` steigt, und einer am letzten Tag, wenn sie `min` verfehlt.
pub(crate) fn check_total(what: &str, per_day: &[u64], limits: Limits) -> Vec<(u64, String)> {
    let sums = per_day.iter().scan(0, |sum, &n| {
        *sum += n as i64;
        Some(*sum)
    });
    let sums: Vec<(u64, i64)> = (1..).zip(sums).collect();
    let above = sums.iter().find(|(_, sum)| limits.exceeded_by(*sum));
    let end = sums.last().copied().unwrap_or_default();
    let below = limits.min.is_some_and(|min| end.1 < min).then_some(&end);
    let allowed = limits.describe(|n| n.to_string());
    let found = above.into_iter().chain(below);
    found
        .map(|&(day, sum)| (day, format!("{what} seit Beginn: {sum}, {allowed}")))
        .collect()
}

/// `BusinessDaysNegative`: `balances` sind die Kontostände der Betriebe je Tag. Ein
/// Verstoß je Betrieb und ununterbrochener Folge, am ersten Tag über der Grenze.
pub(crate) fn check_negative_days(
    balances: &[&BTreeMap<String, Money>],
    limits: Limits,
) -> Vec<(u64, String)> {
    let allowed = limits.describe(|n| n.to_string());
    let mut streaks: BTreeMap<&str, i64> = BTreeMap::new();
    let mut found = Vec::new();
    for (day, balances) in (1..).zip(balances) {
        streaks.retain(|&key, _| balances.contains_key(key));
        for (key, balance) in *balances {
            let streak = streaks.entry(key).or_default();
            if !balance.is_negative() {
                *streak = 0;
                continue;
            }
            *streak += 1;
            if limits.exceeded_by(*streak) && !limits.exceeded_by(*streak - 1) {
                found.push((
                    day,
                    format!(
                        "Betrieb `{key}` im Minus ({balance}), Tage in Folge: {streak}, {allowed}"
                    ),
                ));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RunConfig, run};
    use city_content::{BandMetric, Expectation, Registry, ScenarioDef};
    use std::path::Path;

    fn limits(min: impl Into<Option<i64>>, max: impl Into<Option<i64>>) -> Limits {
        let (min, max) = (min.into(), max.into());
        Limits { min, max }
    }

    fn days_of(found: &[(u64, String)]) -> Vec<u64> {
        found.iter().map(|(day, _)| *day).collect()
    }

    /// Wochen gehen vom Ende des ersten Zahltags zum Ende des nächsten.
    #[test]
    fn weeks_run_from_payday_to_payday() {
        // Stand am Ende von Tag n: n² Cent.
        let totals = |days: i64| -> Vec<Money> { (1..=days).map(|n| Money(n * n)).collect() };
        let growth = |to: i64| (to as u64, Money(to * to - (to - 7) * (to - 7)));
        assert_eq!(weekly_growth(&totals(14), 1), []);
        assert_eq!(weekly_growth(&totals(15), 1), [growth(15)]);
        let year = weekly_growth(&totals(56), 1);
        assert_eq!(year, [15, 22, 29, 36, 43, 50].map(growth));
        // Der erste Zahltag am ersten Tag oder eine Woche später.
        assert_eq!(weekly_growth(&totals(15), 0), [8, 15].map(growth));
        assert_eq!(weekly_growth(&totals(22), 2), [growth(22)]);
        assert_eq!(weekly_growth(&[], 1), []);
    }

    /// Die Grenzen gehören zum Band, ein Cent daneben nicht.
    #[test]
    fn growth_is_checked_to_the_cent() {
        let weeks = [(15, Money(1_000)), (22, Money(-250))];
        let check = |limits| check_growth(&weeks, limits, 25);
        assert_eq!(check(limits(-250, 1_000)), []);
        assert_eq!(
            check(limits(-249, 999)),
            [
                (
                    15,
                    "Geldmenge +10,00 € in der Woche bis Tag 15, erlaubt -2,49 € bis 9,99 €".into()
                ),
                (
                    22,
                    "Geldmenge -2,50 € in der Woche bis Tag 22, erlaubt -2,49 € bis 9,99 €".into()
                ),
            ]
        );
        assert_eq!(days_of(&check(limits(None, 999))), [15]);
        assert_eq!(days_of(&check(limits(0, None))), [22]);
        assert_eq!(
            check_growth(&[], limits(0, None), 14),
            [(
                14,
                "Geldmenge: keine ganze Woche nach dem ersten Zahltag".into()
            )]
        );
    }

    /// Tageswerte werden summiert; gemeldet wird einmal, am Tag des Bruchs.
    #[test]
    fn totals_add_up_the_days() {
        let check = |limits| check_total("Räumungen", &[0, 1, 0, 2, 1], limits);
        assert_eq!(check(limits(4, 4)), []);
        assert_eq!(
            check(limits(None, 2)),
            [(4, "Räumungen seit Beginn: 3, erlaubt höchstens 2".into())]
        );
        assert_eq!(days_of(&check(limits(None, 0))), [2]);
        assert_eq!(
            check(limits(5, None)),
            [(5, "Räumungen seit Beginn: 4, erlaubt mindestens 5".into())]
        );
    }

    /// Acht Tage in Folge verletzen höchstens sieben; ein Tag ohne Minus dazwischen
    /// beginnt neu. Null ist kein Minus.
    #[test]
    fn negative_days_count_in_a_row() {
        let days = |cents: &[i64]| -> Vec<BTreeMap<String, Money>> {
            let day = |&c: &i64| BTreeMap::from([("a".into(), Money(c)), ("b".into(), Money(1))]);
            cents.iter().map(day).collect()
        };
        let check = |cents: &[i64]| {
            let days = days(cents);
            check_negative_days(&days.iter().collect::<Vec<_>>(), limits(None, 7))
        };
        assert_eq!(check(&[-1; 7]), []);
        assert_eq!(
            check(&[-1; 10]),
            [(
                8,
                "Betrieb `a` im Minus (-0,01 €), Tage in Folge: 8, erlaubt höchstens 7".into()
            )]
        );
        let mut interrupted = [-1; 15];
        interrupted[7] = 0;
        assert_eq!(check(&interrupted), []);
        // Je Folge ein Verstoß.
        let mut twice = [-1; 17];
        twice[8] = 0;
        assert_eq!(days_of(&check(&twice)), [8, 17]);
        // Ein fehlendes Konto unterbricht die Folge.
        let mut gap = days(&[-1; 14]);
        gap[6].clear();
        let gap: Vec<_> = gap.iter().collect();
        assert_eq!(check_negative_days(&gap, limits(None, 7)), []);
    }

    /// Lauf im Grundviertel mit genau einem Band.
    fn report(days: u64, metric: BandMetric, limits: Limits) -> crate::Report {
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let mut registry = Registry::load_dir(content).unwrap();
        let mut scenario = ScenarioDef::ad_hoc("mini", 1, days);
        let Limits { min, max } = limits;
        scenario.expectations = vec![Expectation::Band { metric, min, max }];
        scenario.apply(&mut registry).unwrap();
        run(&RunConfig::from_scenario(&scenario), &registry).unwrap()
    }

    /// Ein zu enges Band schlägt im echten Lauf mit Tag und Messwert fehl. Der Wert
    /// steht auch im Report, nur am Ende der Woche.
    #[test]
    fn a_narrow_band_fails_with_day_and_value() {
        let report = report(15, BandMetric::MoneyGrowthPerWeek, limits(None, 1));
        let total = |day: usize| report.days[day - 1].money.total;
        let growth = total(15) - total(8);
        assert!(growth > Money(1));
        let found: Vec<String> = report.violations.iter().map(|v| v.to_string()).collect();
        assert_eq!(
            found,
            [format!(
                "Tag 15, Regel „Band“: Geldmenge +{growth} in der Woche bis Tag 15, erlaubt \
                 höchstens 0,01 €"
            )]
        );
        for d in &report.days {
            assert_eq!(d.money.week_growth, (d.day == 15).then_some(growth));
        }
        let csv = report.to_csv();
        let row = format!("\n15,geldmenge_woche,,{}\n", growth.cents());
        assert!(csv.contains(&row));
        assert_eq!(csv.matches(",geldmenge_woche,").count(), 1);
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["days"][14]["money"]["week_growth"], growth.cents());
        assert_eq!(json["days"][13]["money"].get("week_growth"), None);
    }

    /// Ein zu kurzer Lauf ist ein Verstoß, kein Fehler: Der Report kommt trotzdem.
    #[test]
    fn a_short_run_violates_the_growth_band() {
        let report = report(2, BandMetric::MoneyGrowthPerWeek, limits(0, None));
        assert_eq!(report.days.len(), 2);
        let found: Vec<String> = report.violations.iter().map(|v| v.to_string()).collect();
        assert_eq!(
            found,
            ["Tag 2, Regel „Band“: Geldmenge: keine ganze Woche nach dem ersten Zahltag"]
        );
    }
}
