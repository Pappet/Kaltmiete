//! Pfand sammeln des Spielers (Issue #177, Notiz 0081): Zeit, Ertrag und Anteil am Leergut des
//! Viertels, dazu die Erwartung „Spieler sammelt Pfand“. Gezählt wird, was der Autopilot in
//! den Tasks [`TASKS`] tut; sammelt der Spieler von Hand, gibt es keine Sammelzeit.

use crate::Violation;
use city_content::{Expectation, FORAGE_TASK as FORAGE};
use city_core::{AgentId, Money, SimTime};
use city_sim::goods::empties::{EmptiesEvent, EmptiesEventKind};
use city_sim::{SimWorld, TaskEvent, TaskEventKind};
use serde::Serialize;
use std::collections::BTreeMap;

const RETURN: &str = "deposit.forage_return";
const STORE: &str = "deposit.store";
const FETCH: &str = "deposit.fetch";
/// Absuchen, abgeben, zu Hause lagern und wieder holen, jeweils samt Weg.
const TASKS: [&str; 4] = [FORAGE, RETURN, STORE, FETCH];

/// Was der Spieler sammelte, an einem Tag oder im ganzen Lauf.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ForageMetrics {
    /// Minuten in den Tasks, auch in abgebrochenen (`spieler_sammeln_minuten`).
    pub minutes: u64,
    /// In Außenbereichen gefunden, Stück (`spieler_leergut_gefunden`).
    pub found: u64,
    /// Stück, die er zu Hause ablegte (`spieler_leergut_gelagert`).
    pub stored: u64,
    /// Am Automaten abgegeben, auch eigenes (`spieler_leergut_abgegeben`), und das Pfand
    /// dafür.
    pub returned: u64,
    pub paid_out: Money,
    /// Leergut, das alle zusammen abgaben, und neues im Viertel.
    pub returned_by_all: u64,
    pub new_empties: u64,
}

impl ForageMetrics {
    fn add(&mut self, day: &Self) {
        self.minutes += day.minutes;
        self.found += day.found;
        self.stored += day.stored;
        self.returned += day.returned;
        self.paid_out += day.paid_out;
        self.returned_by_all += day.returned_by_all;
        self.new_empties += day.new_empties;
    }

    /// Rechnet die in Ticks gesammelte Zeit um.
    fn in_minutes(mut self) -> Self {
        self.minutes /= SimTime::TICKS_PER_MINUTE;
        self
    }

    /// Pfand je Sammelstunde, abgerundet; `None` ohne Sammelzeit.
    pub fn per_hour(&self) -> Option<Money> {
        let cents = (self.paid_out.cents() * 60).checked_div(self.minutes as i64);
        cents.map(Money)
    }

    /// Anteil am abgegebenen Leergut in Prozent, abgerundet.
    pub fn share_percent(&self) -> Option<u64> {
        (self.returned * 100).checked_div(self.returned_by_all)
    }

    pub(crate) fn csv_rows(&self) -> Vec<(&'static str, &'static str, String)> {
        if *self == Self::default() || self.minutes == 0 && self.returned == 0 {
            return Vec::new();
        }
        let mut rows = vec![
            ("spieler_sammeln_minuten", "", self.minutes.to_string()),
            ("spieler_leergut_gefunden", "", self.found.to_string()),
            ("spieler_leergut_gelagert", "", self.stored.to_string()),
            ("spieler_leergut_abgegeben", "", self.returned.to_string()),
        ];
        if let Some(per_hour) = self.per_hour() {
            let cents = per_hour.cents().to_string();
            rows.push(("spieler_pfand_je_stunde_cent", "", cents));
        }
        if let Some(share) = self.share_percent() {
            rows.push(("spieler_leergut_anteil_prozent", "", share.to_string()));
        }
        rows
    }
}

/// Zählt im Lauf mit.
#[derive(Default)]
pub(crate) struct ForageLog {
    /// Noch nicht abgeschlossene Spieltage, die Zeit in Ticks statt Minuten.
    days: BTreeMap<u64, ForageMetrics>,
    /// Summe der abgeschlossenen, ebenso.
    total: ForageMetrics,
    /// Beginn des laufenden Tasks.
    open: Option<SimTime>,
}

impl ForageLog {
    fn day(&mut self, at: SimTime) -> &mut ForageMetrics {
        self.days.entry(at.day()).or_default()
    }

    /// Schließt den laufenden Task um `at`, je Tag anteilig.
    fn close(&mut self, at: SimTime) {
        let Some(mut from) = self.open.take() else {
            return;
        };
        while from < at {
            let midnight = SimTime::at(from.day() + 1, 0, 0);
            let to = at.min(midnight);
            // In Ticks gesammelt; `in_minutes` rechnet um.
            self.day(from).minutes += to.ticks() - from.ticks();
            from = to;
        }
    }

    pub(crate) fn observe_task(&mut self, player: Option<AgentId>, event: &TaskEvent) {
        if player != Some(event.agent) {
            return;
        }
        match event.kind {
            TaskEventKind::Started { .. } => {
                self.close(event.at);
                if TASKS.contains(&event.task_id.as_str()) {
                    self.open = Some(event.at);
                }
            }
            TaskEventKind::Finished | TaskEventKind::Aborted(_) => {
                self.close(event.at);
                if event.task_id == STORE && event.kind == TaskEventKind::Finished {
                    self.day(event.at).stored += 1;
                }
            }
            _ => {}
        }
    }

    pub(crate) fn observe_empties(&mut self, sim: &SimWorld, events: &[EmptiesEvent]) {
        let player = sim.player();
        for event in events {
            let day = self.day(event.at);
            match event.kind {
                EmptiesEventKind::New { .. } => day.new_empties += 1,
                EmptiesEventKind::PaidOut {
                    agent,
                    units,
                    amount,
                    ..
                } => {
                    day.returned_by_all += u64::from(units);
                    if player == Some(agent) {
                        day.returned += u64::from(units);
                        day.paid_out += amount;
                    }
                }
                EmptiesEventKind::Collected { agent, units, .. } if player == Some(agent) => {
                    day.found += u64::from(units);
                }
                _ => {}
            }
        }
    }

    /// Kennzahlen des Spieltags `day` (0-basiert), der gerade endet. Ein laufender Task
    /// zählt bis Mitternacht.
    pub(crate) fn day_end(&mut self, day: u64) -> ForageMetrics {
        let midnight = SimTime::at(day + 1, 0, 0);
        if self.open.is_some_and(|from| from < midnight) {
            self.close(midnight);
            self.open = Some(midnight);
        }
        let metrics = self.days.remove(&day).unwrap_or_default();
        self.total.add(&metrics);
        metrics.in_minutes()
    }

    /// Kennzahlen des ganzen Laufs, nach dem letzten Tagesende.
    pub(crate) fn finish(mut self) -> ForageMetrics {
        for day in self.days.values() {
            self.total.add(day);
        }
        self.total.in_minutes()
    }
}

/// Erwartung „Spieler sammelt Pfand“ über den ganzen Lauf.
pub(crate) fn check(rule: &Expectation, total: &ForageMetrics, end: SimTime) -> Vec<Violation> {
    let Expectation::PlayerForages {
        min_share_percent,
        min_per_hour,
        max_per_hour,
    } = rule
    else {
        return Vec::new();
    };
    let mut messages = Vec::new();
    match total.share_percent() {
        Some(share) if share >= u64::from(*min_share_percent) => {}
        share => messages.push(format!(
            "{} von {} abgegebenen Stücken ({} %), verlangt {min_share_percent} %",
            total.returned,
            total.returned_by_all,
            share.unwrap_or(0)
        )),
    }
    match total.per_hour() {
        Some(earned) if (*min_per_hour..=*max_per_hour).contains(&earned) => {}
        Some(earned) => messages.push(format!(
            "{earned} je Sammelstunde, erwartet {min_per_hour} bis {max_per_hour}"
        )),
        None => messages.push("hat nie gesammelt".into()),
    }
    let violation = |message| Violation {
        day: end.day(),
        at: end,
        agent: Some("Spieler".into()),
        rule: rule.rule().into(),
        message,
    };
    messages.into_iter().map(violation).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use city_sim::{AccountId, TaskEvent};

    const ME: AgentId = AgentId(7);

    fn task(at: SimTime, task_id: &str, kind: TaskEventKind) -> TaskEvent {
        TaskEvent {
            at,
            agent: ME,
            task_id: task_id.into(),
            step: 0,
            object_id: None,
            interaction_id: None,
            kind,
        }
    }

    /// Sammelzeit: alle vier Tasks samt Weg, über Mitternacht geteilt; ein neuer Task beendet
    /// den alten, und andere Agenten und Tasks zählen nicht.
    #[test]
    fn time_is_split_by_day() {
        let started = || TaskEventKind::Started { route_ticks: 0 };
        let mut log = ForageLog::default();
        let see = |log: &mut ForageLog, event: TaskEvent| log.observe_task(Some(ME), &event);
        see(&mut log, task(SimTime::at(0, 23, 50), FORAGE, started()));
        let first = log.day_end(0);
        let mut see = |event: TaskEvent| see(&mut log, event);
        see(task(SimTime::at(1, 0, 20), STORE, started()));
        see(task(SimTime::at(1, 0, 25), STORE, TaskEventKind::Finished));
        see(task(SimTime::at(1, 1, 0), "bed.sleep", started()));
        see(task(
            SimTime::at(1, 7, 0),
            "bed.sleep",
            TaskEventKind::Finished,
        ));
        let other = TaskEvent {
            agent: AgentId(8),
            ..task(SimTime::at(1, 8, 0), FORAGE, started())
        };
        see(other);
        see(task(SimTime::at(1, 23, 0), RETURN, started()));
        let second = log.day_end(1);
        let total = log.finish();
        assert_eq!((first.minutes, second.minutes), (10, 85));
        assert_eq!((total.minutes, total.stored), (95, 1));
    }

    /// Jede Grenze wird bei ihrem Fehler rot, sonst bleibt die Regel still.
    #[test]
    fn rule_reports_each_limit() {
        let rule = Expectation::PlayerForages {
            min_share_percent: 40,
            min_per_hour: Money(176),
            max_per_hour: Money(265),
        };
        let run = |returned, paid_out, minutes| ForageMetrics {
            minutes,
            returned,
            paid_out: Money(paid_out),
            returned_by_all: 100,
            ..ForageMetrics::default()
        };
        let messages = |total: &ForageMetrics| -> Vec<String> {
            let found = check(&rule, total, SimTime::at(7, 0, 0));
            found.into_iter().map(|v| v.message).collect()
        };
        assert_eq!(messages(&run(40, 352, 120)), [""; 0]);
        assert_eq!(messages(&run(40, 530, 120)), [""; 0]);
        for (total, expected) in [
            (run(39, 400, 120), "39 von 100"),
            (run(40, 351, 120), "1,75 € je Sammelstunde"),
            (run(40, 532, 120), "2,66 € je Sammelstunde"),
            (run(40, 0, 0), "nie gesammelt"),
        ] {
            let found = messages(&total);
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(found[0].contains(expected), "{found:?}");
        }
        assert_eq!(
            check(&Expectation::DepositBacked, &run(0, 0, 0), SimTime::ZERO).len(),
            0
        );
    }

    /// Abgegebenes anderer zählt nur zum Anteil.
    #[test]
    fn share_counts_everyone() {
        let registry = city_content::Registry::load_dir(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"),
        )
        .unwrap();
        let mut sim = SimWorld::new(1, &registry);
        sim.populate_district(&registry, "mini").unwrap();
        let start = city_content::PlayerStartDef::default();
        let me = sim.spawn_player(&registry, "mini", &start).unwrap();
        let paid = |agent, units, cents| EmptiesEvent {
            at: SimTime::at(0, 9, 0),
            kind: EmptiesEventKind::PaidOut {
                agent,
                household: AccountId::Household(city_core::HouseholdId(1)),
                amount: Money(cents),
                value: Money(cents),
                units,
            },
        };
        let mut log = ForageLog::default();
        log.observe_empties(&sim, &[paid(me, 2, 50), paid(AgentId(1), 3, 75)]);
        log.day_end(0);
        let total = log.finish();
        assert_eq!((total.returned, total.returned_by_all), (2, 5));
        assert_eq!(
            (total.paid_out, total.share_percent()),
            (Money(50), Some(40))
        );
        assert_eq!(total.per_hour(), None);
    }
}
