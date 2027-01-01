//! Kennzahlen der Flaschensammler und die Erwartung „Ertrag des Sammlers“ (Issue
//! #79, Notiz 0046). Sammler ist, wessen Rolle die Pflicht [`ROUND_TASK`] hat.
//! Ohne Sammler steht davon nichts im Report.

use crate::context::Resident;
use crate::status::SickDays;
use city_core::{AgentId, Money, SimTime};
use city_sim::goods::empties::{EmptiesEvent, EmptiesEventKind};
use city_sim::{PlaceIndex, SimWorld};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Runde durch einen Außenbereich und Einlösen am Automaten: beides zusammen ist
/// die Arbeit eines Sammlers.
pub(crate) const ROUND_TASK: &str = "deposit.collect_round";
pub(crate) const RETURN_TASK: &str = "deposit.return_all";

const DAYS_PER_WEEK: usize = 7;

/// Die Sammler an einem Spieltag.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CollectorMetrics {
    /// Je Sammler, auch an freien Tagen.
    pub people: BTreeMap<String, CollectorDay>,
    /// Abgesuchte Außenbereiche je Zone (`sammler_runden`), auch vergeblich oder
    /// abgebrochen.
    pub rounds: BTreeMap<String, u64>,
}

/// Ein Sammler an einem Spieltag.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CollectorDay {
    /// Am Automaten ausgezahltes Pfand, auch für eigenes Leergut
    /// (`sammler_pfand_cent`).
    pub paid_out: Money,
    /// Minuten mit Sammeln und Einlösen samt Wegen (`sammler_stunden`).
    pub minutes: u64,
    /// In Außenbereichen eingesammelte Stücke (`sammler_stueck`).
    pub units: u64,
}

/// Ertrag eines Sammlers in einer vollen Woche, Montag bis Sonntag.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CollectorWeek {
    /// Woche des Laufs, ab 1.
    pub week: u64,
    #[serde(skip)]
    pub agent: AgentId,
    pub collector: String,
    pub paid_out: Money,
    pub minutes: u64,
    /// Pfand je Sammelstunde, abgerundet; `None` ohne Arbeit.
    pub per_hour: Option<Money>,
    /// Tage mit Krankmeldung.
    pub sick_days: u64,
}

impl CollectorMetrics {
    pub fn is_empty(&self) -> bool {
        self.people.is_empty()
    }

    /// CSV-Zeilen als (Kennzahl, Schlüssel, Wert).
    pub(crate) fn csv_rows(&self) -> Vec<(&'static str, &str, String)> {
        let mut rows: Vec<(&'static str, &str, String)> = Vec::new();
        for (who, d) in &self.people {
            let hours = format!("{:.2}", d.minutes as f64 / 60.0);
            rows.push(("sammler_pfand_cent", who, d.paid_out.cents().to_string()));
            rows.push(("sammler_stunden", who, hours));
            rows.push(("sammler_stueck", who, d.units.to_string()));
        }
        let rounds = self.rounds.iter();
        rows.extend(rounds.map(|(zone, n)| ("sammler_runden", &**zone, n.to_string())));
        rows
    }
}

/// Ereignisse der Sammler je Spieltag.
pub(crate) struct CollectorLog {
    agents: BTreeSet<AgentId>,
    days: BTreeMap<u64, CollectorMetrics>,
}

impl CollectorLog {
    /// `residents`: die Bewohner beim Start des Laufs.
    pub(crate) fn new(residents: &BTreeMap<AgentId, Resident>) -> Self {
        let collects = |r: &Resident| r.duty_tags.iter().any(|t| t == ROUND_TASK);
        let agents = residents.iter().filter(|(_, r)| collects(r));
        Self {
            agents: agents.map(|(&id, _)| id).collect(),
            days: BTreeMap::new(),
        }
    }

    pub(crate) fn observe(&mut self, sim: &SimWorld, events: &[EmptiesEvent]) {
        let places = sim.world().resource::<PlaceIndex>();
        for event in events {
            match event.kind {
                EmptiesEventKind::PaidOut { agent, amount, .. } if self.agents.contains(&agent) => {
                    self.person(event.at, agent).paid_out += amount;
                }
                EmptiesEventKind::Collected {
                    agent,
                    place,
                    units,
                } if self.agents.contains(&agent) => {
                    self.person(event.at, agent).units += u64::from(units);
                    let zone = places.meta(place).map(|m| m.key.clone());
                    let day = self.days.entry(event.at.day()).or_default();
                    *day.rounds.entry(zone.unwrap_or_default()).or_default() += 1;
                }
                _ => {}
            }
        }
    }

    fn person(&mut self, at: SimTime, agent: AgentId) -> &mut CollectorDay {
        let day = self.days.entry(at.day()).or_default();
        day.people.entry(agent.to_string()).or_default()
    }

    /// Kennzahlen des Spieltags `day` (0-basiert); `worked` sind die Ticks, die
    /// jemand an ihm sammelte oder einlöste.
    pub(crate) fn day_end(
        &mut self,
        day: u64,
        worked: &BTreeMap<AgentId, u64>,
    ) -> CollectorMetrics {
        let mut metrics = self.days.remove(&day).unwrap_or_default();
        for &agent in &self.agents {
            let person = metrics.people.entry(agent.to_string()).or_default();
            let ticks = worked.get(&agent).copied().unwrap_or(0);
            person.minutes = ticks / SimTime::TICKS_PER_MINUTE;
        }
        metrics
    }

    /// Erträge je voller Woche des Laufs, der an einem Montag beginnt. Wer nach
    /// `left` vor ihrem Ende auszog, fehlt in der Woche.
    pub(crate) fn weeks(
        &self,
        days: &[&CollectorMetrics],
        left: impl Fn(AgentId) -> Option<SimTime>,
        sick: &SickDays,
    ) -> Vec<CollectorWeek> {
        let mut weeks = Vec::new();
        for (week, days) in (1..).zip(days.as_chunks::<DAYS_PER_WEEK>().0) {
            let last = week * DAYS_PER_WEEK as u64;
            let end = SimTime::at(last, 0, 0);
            for &agent in &self.agents {
                if left(agent).is_some_and(|at| at < end) {
                    continue;
                }
                let collector = agent.to_string();
                let of_day = |d: &&CollectorMetrics| d.people.get(&collector).cloned();
                let own: Vec<CollectorDay> = days.iter().filter_map(of_day).collect();
                let paid_out: Money = own.iter().map(|d| d.paid_out).sum();
                let minutes: u64 = own.iter().map(|d| d.minutes).sum();
                let per_hour = (paid_out.cents() * 60).checked_div(minutes as i64);
                let of_week = last - DAYS_PER_WEEK as u64..last;
                let sick_days = of_week.filter(|&day| sick.contains(&(agent, day)));
                weeks.push(CollectorWeek {
                    week,
                    agent,
                    collector,
                    paid_out,
                    minutes,
                    per_hour: per_hour.map(Money),
                    sick_days: sick_days.count() as u64,
                });
            }
        }
        weeks
    }
}

/// Erwartung „Ertrag des Sammlers“: Jede volle Woche liegt zwischen `min` und
/// `max`, eine mit Krankmeldung nur nicht über `max`. Gibt es keine, ist das ein Verstoß, sonst wäre die Regel leer grün.
/// Liefert Tag (1-basiert), Sammler und Meldung.
pub(crate) fn check_income(
    weeks: &[CollectorWeek],
    (min, max): (Money, Money),
    days: u64,
) -> Vec<(u64, Option<AgentId>, String)> {
    if weeks.is_empty() {
        let message = "kein Sammler über eine volle Woche, Montag bis Sonntag";
        return vec![(days, None, message.to_owned())];
    }
    let off = weeks.iter().filter(|w| {
        let too_low = w.paid_out < min && w.sick_days == 0;
        too_low || w.paid_out > max
    });
    off.map(|w| {
        let (week, paid) = (w.week, w.paid_out);
        let message = match w.sick_days {
            0 => format!("Woche {week}: {paid} Pfand, erwartet {min} bis {max}"),
            sick => {
                format!("Woche {week}, davon {sick} krank: {paid} Pfand, erwartet höchstens {max}")
            }
        };
        (week * DAYS_PER_WEEK as u64, Some(w.agent), message)
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RunConfig, run};
    use city_content::{Expectation, HouseholdOverride, Registry, ScenarioDef};
    use city_core::PlaceId;
    use city_sim::{AccountId, TaskEventKind};
    use std::path::Path;

    fn content() -> Registry {
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        Registry::load_dir(content).unwrap()
    }

    /// Zwei Tage im Grundviertel, mit und ohne Sammler in `a_flat_4`. Der aus `a_flat_1`
    /// setzt aus.
    fn report(collector: bool) -> crate::Report {
        report_with(collector, Vec::new())
    }

    fn report_with(collector: bool, expectations: Vec<Expectation>) -> crate::Report {
        let (registry, config) = setup(collector, expectations);
        run(&config, &registry).unwrap()
    }

    fn setup(collector: bool, expectations: Vec<Expectation>) -> (Registry, RunConfig) {
        let mut scenario = ScenarioDef::ad_hoc("mini", 1, 2);
        let mut set_role = |unit: &str, member, role: &str| {
            let home = HouseholdOverride {
                member_roles: BTreeMap::from([(member, role.to_owned())]),
                ..HouseholdOverride::default()
            };
            scenario.households.insert(unit.into(), home);
        };
        set_role("a_flat_1", 3, "unemployed");
        if collector {
            set_role("a_flat_4", 1, "bottle_collector");
        }
        scenario.expectations = expectations;
        let mut registry = content();
        scenario.apply(&mut registry).unwrap();
        (registry, RunConfig::from_scenario(&scenario))
    }

    /// Ein Sammler steht an jedem Tag im Report, mit denselben Zahlen im CSV; ohne
    /// Sammler steht dort nichts von ihm.
    #[test]
    fn report_shows_a_collector_only_if_there_is_one() {
        let with = report(true);
        let csv = with.to_csv();
        for d in &with.days {
            let (who, person) = d.collectors.people.iter().next().unwrap();
            assert_eq!(d.collectors.people.len(), 1);
            assert!(person.paid_out.is_positive() && person.units > 0, "{d:?}");
            assert!((120..300).contains(&person.minutes), "{}", person.minutes);
            // Einlösen steht auch unter dem Pfand je Haushalt.
            let home = d.deposit.paid_out.get("mini/a_flat_4");
            assert_eq!(home, Some(&person.paid_out));
            let rounds = &d.collectors.rounds;
            assert_eq!(rounds.len(), 11, "{rounds:?}");
            for row in [
                format!("sammler_pfand_cent,{who},{}", person.paid_out.cents()),
                format!("sammler_stunden,{who},{:.2}", person.minutes as f64 / 60.0),
                format!("sammler_stueck,{who},{}", person.units),
                format!("sammler_runden,tram_stop,{}", rounds["tram_stop"]),
            ] {
                assert!(csv.contains(&format!("\n{},{row}\n", d.day)), "{row}");
            }
        }
        let json = serde_json::to_value(&with).unwrap();
        assert!(json["days"][0]["collectors"]["people"].is_object());
        assert_eq!(with.collector_weeks, [], "keine volle Woche");

        let without = report(false);
        assert!(!without.to_csv().contains("sammler"));
        let json = serde_json::to_value(&without).unwrap();
        assert_eq!(json.get("collector_weeks"), None);
        assert_eq!(json["days"][0].get("collectors"), None);
    }

    /// Die Minuten umfassen Runde und Einlösen, je vom Aufbruch bis zum Ende.
    #[test]
    fn minutes_cover_rounds_and_returns() {
        let (registry, config) = setup(true, Vec::new());
        let report = run(&config, &registry).unwrap();
        let (mut sim, _) = crate::build_world(&config, &registry).unwrap();
        let mut begun: Option<SimTime> = None;
        let mut spent: BTreeMap<(&str, u64), u64> = BTreeMap::new();
        for hour in 1..=config.days * 24 {
            sim.run_until(SimTime::at(0, hour, 0), true);
            for event in sim.drain_task_events() {
                let tasks = [ROUND_TASK, RETURN_TASK];
                let Some(task) = tasks.into_iter().find(|&t| t == event.task_id) else {
                    continue;
                };
                match event.kind {
                    TaskEventKind::Started { .. } => begun = Some(event.at),
                    TaskEventKind::Finished | TaskEventKind::Aborted(_) => {
                        let ticks = event.at - begun.take().unwrap();
                        *spent.entry((task, event.at.day())).or_default() += ticks;
                    }
                    _ => {}
                }
            }
        }
        for (day, d) in (0..).zip(&report.days) {
            let [round, back] = [ROUND_TASK, RETURN_TASK].map(|task| spent[&(task, day)]);
            assert!(round > 0 && back > 0);
            let person = d.collectors.people.values().next().unwrap();
            assert_eq!(person.minutes, (round + back) / SimTime::TICKS_PER_MINUTE);
        }
    }

    /// Ohne volle Woche ist die Erwartung verletzt, nicht leer erfüllt.
    #[test]
    fn income_without_a_full_week_is_a_violation() {
        let expectation = Expectation::CollectorIncome {
            min: Money::ZERO,
            max: Money(i64::MAX),
        };
        let report = report_with(true, vec![expectation]);
        let found: Vec<String> = report.violations.iter().map(|v| v.to_string()).collect();
        assert_eq!(
            found,
            [
                "Tag 2, Regel „Ertrag des Sammlers“: kein Sammler über eine volle Woche, \
              Montag bis Sonntag"
            ]
        );
    }

    /// Nur Sammler zählen, volle Wochen von Montag bis Sonntag, und wer vor
    /// Sonntagnacht auszog, fehlt in der Woche. Gerundet wird nach unten.
    #[test]
    fn weeks_are_full_and_attended() {
        let mut sim = SimWorld::new(1, &content());
        sim.populate_district(&content(), "mini").unwrap();
        let [a, b, other] = [1, 2, 3].map(AgentId);
        let zone: PlaceId = sim
            .world()
            .resource::<PlaceIndex>()
            .place_id("sidewalk_a")
            .unwrap();
        let event = |day, kind| EmptiesEvent {
            at: SimTime::at(day, 12, 0),
            kind,
        };
        let paid = |day, agent, cents| {
            event(
                day,
                EmptiesEventKind::PaidOut {
                    agent,
                    household: AccountId::Household(city_core::HouseholdId(1)),
                    amount: Money(cents),
                    value: Money(cents),
                    units: 1,
                },
            )
        };
        let round = |day, agent, units| {
            let place = zone;
            event(
                day,
                EmptiesEventKind::Collected {
                    agent,
                    place,
                    units,
                },
            )
        };
        let mut log = CollectorLog {
            agents: BTreeSet::from([a, b]),
            days: BTreeMap::new(),
        };
        log.observe(
            &sim,
            &[
                paid(0, a, 1000),
                paid(6, a, 1001),
                paid(7, a, 7501),
                paid(14, a, 9999),
                paid(3, b, 1999),
                paid(3, other, 5000),
                round(0, a, 4),
                round(0, a, 0),
                round(0, other, 9),
            ],
        );
        let minute = SimTime::TICKS_PER_MINUTE;
        let days: Vec<CollectorMetrics> = (0..16)
            .map(|day| log.day_end(day, &BTreeMap::from([(a, 60 * minute)])))
            .collect();
        let first = &days[0];
        assert_eq!(first.people[&a.to_string()].units, 4);
        assert_eq!(first.rounds, BTreeMap::from([("sidewalk_a".into(), 2)]));
        // Wer kein Sammler ist, fehlt an jedem Tag, auch bei seiner Auszahlung.
        let others = |d: &CollectorMetrics| d.people.contains_key(&other.to_string());
        assert!(!days.iter().any(others));

        let moved = SimTime::at(13, 23, 59);
        let days: Vec<&CollectorMetrics> = days.iter().collect();
        let weeks = log.weeks(
            &days,
            |agent| (agent == b).then_some(moved),
            &SickDays::new(),
        );
        let rows: Vec<_> = weeks
            .iter()
            .map(|w| (w.week, w.agent, w.paid_out, w.per_hour))
            .collect();
        assert_eq!(
            rows,
            [
                (1, a, Money(2001), Some(Money(285))),
                (1, b, Money(1999), None),
                (2, a, Money(7501), Some(Money(1071))),
            ]
        );
        let band = (Money(2000), Money(7500));
        assert_eq!(
            check_income(&weeks, band, 16),
            [
                (
                    7,
                    Some(b),
                    "Woche 1: 19,99 € Pfand, erwartet 20,00 € bis 75,00 €".into()
                ),
                (
                    14,
                    Some(a),
                    "Woche 2: 75,01 € Pfand, erwartet 20,00 € bis 75,00 €".into()
                ),
            ]
        );
        // Die Grenzen selbst gehören zum Band.
        let exact = (Money(1999), Money(7501));
        assert_eq!(check_income(&weeks, exact, 16), []);
        let none = check_income(&[], band, 6);
        assert_eq!((none.len(), none[0].0, none[0].1), (1, 6, None));

        // Krank zählt je Person und Woche und hebt nur die Untergrenze auf.
        let check = |sick: &[(AgentId, u64)]| -> Vec<String> {
            let sick = sick.iter().copied().collect();
            let weeks = log.weeks(&days, |_| None, &sick);
            let off = check_income(&weeks, band, 16);
            off.into_iter().map(|(.., message)| message).collect()
        };
        let low = "Woche 1: 19,99 € Pfand, erwartet 20,00 € bis 75,00 €";
        let empty = "Woche 2: 0,00 € Pfand, erwartet 20,00 € bis 75,00 €";
        let high = "Woche 2: 75,01 € Pfand, erwartet 20,00 € bis 75,00 €";
        assert_eq!(check(&[]), [low, high, empty]);
        assert_eq!(check(&[(a, 0), (a, 6), (b, 14)]), [low, high, empty]);
        assert_eq!(check(&[(b, 6)]), [high, empty]);
        let high = "Woche 2, davon 2 krank: 75,01 € Pfand, erwartet höchstens 75,00 €";
        assert_eq!(check(&[(b, 0), (b, 7), (a, 7), (a, 13)]), [high]);
    }
}
