//! Instandhaltungs-Kennzahlen (Issue #54, Entwurf 9.1): am Ende jedes Tages die
//! gehashten Zähler (`DefectCounters`, `CraftCounters`) und der Zustand
//! (`Defects`, `CraftJobs`, `ObjectState`); nur die Auslastung des Handwerkers
//! kommt aus den Task-Ereignissen. Die Erwartung „Reparaturzeit“ prüft je Tag die
//! an diesem Tag behobenen gemeldeten Defekte und am Laufende die noch offenen
//! (9.2).

use crate::context::RunContext;
use crate::{Violation, clock, payer_key};
use city_content::Expectation;
use city_core::{ObjectId, SimTime};
use city_sim::craft::{CraftJobs, JobStatus};
use city_sim::maintenance::{Defect, DefectCounters, Defects, WearCatalog};
use city_sim::objects::ObjectState;
use city_sim::{ObjectIndex, SimWorld, SmartObject};
use serde::Serialize;
use std::collections::BTreeMap;

/// Instandhaltung am Ende eines Spieltags (Issue #54, Entwurf 9.1). Zähler
/// sind kumuliert seit dem Start, Bestände gelten am Tagesende. Schlüssel
/// der Typen ist die Objekttyp-ID (`faucet`, `radiator` …).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct MaintenanceMetrics {
    /// Je Objekttyp: Ausfälle, Meldungen, Behebungen (mit und ohne Meldung).
    pub failures: BTreeMap<String, u64>,
    pub reports: BTreeMap<String, u64>,
    pub fixes: BTreeMap<String, u64>,
    /// Mittlere und größte Reaktionszeit Meldung → Behebung in Minuten, je
    /// Typ. Das Mittel teilt durch die Behebungen gemeldeter Defekte, nicht
    /// durch alle Behebungen (Kritik 1 I11).
    pub reaction_mean_minutes: BTreeMap<String, u32>,
    pub reaction_max_minutes: BTreeMap<String, u32>,
    /// Offene Defekte, davon ungemeldet.
    pub open_defects: u32,
    pub unreported_defects: u32,
    /// Alter des ältesten offenen gemeldeten Defekts in Minuten (für #60).
    pub oldest_open_minutes: Option<u32>,
    /// Aufträge in `Queued`, `Assigned` oder `Underway`.
    pub open_jobs: u32,
    /// Aufträge: vergeben, erledigt, storniert, mit Anfahrt, zurück in die
    /// Schlange (davon `Unreachable`), Zuteilung abgelaufen, aufgegeben,
    /// ohne Kosten storniert, Buchung gescheitert (Reparatur, Anfahrt).
    pub jobs_ordered: u64,
    pub jobs_done: u64,
    pub jobs_cancelled: u64,
    pub call_outs: u64,
    pub requeued: u64,
    pub requeued_unreachable: u64,
    pub assign_expired: u64,
    pub gave_up: u64,
    pub stale_cancelled: u64,
    pub unpaid: u64,
    pub call_out_unpaid: u64,
    /// Von der Eigentümer-Regel mangels Geld verschoben.
    pub deferred_for_funds: u64,
    /// Mittlere gemeldete Wartezeit über alle Vergaben, Minuten.
    pub quoted_wait_mean_minutes: u32,
    /// Auslastung der Handwerker an diesem Tag: Zeit in `craft.job` durch
    /// Zeit in `craft.job` und `craft.standby`, Promille; 0 ohne beides.
    pub craftsman_utilization_permille: u32,
    /// Gebuchte Kosten je Zahler (Reparatur und Anfahrt), ganze Cent.
    pub cost_by_payer: BTreeMap<String, i64>,
    /// Objekte mit Objekt-RNG unter ihrer Ausfallschwelle, je Typ (#58).
    pub below_threshold: BTreeMap<String, u32>,
    /// Verstöße gegen „Reparaturzeit“ an diesem Tag (9.2).
    pub repair_time_violations: u32,
}

impl MaintenanceMetrics {
    /// CSV-Zeilen als (Kennzahl, Schlüssel, Wert); das Alter des ältesten Mangels nur,
    /// wenn einer offen und gemeldet ist.
    pub(crate) fn csv_rows(&self) -> Vec<(&'static str, &'static str, u64)> {
        let mut rows = vec![
            ("failures_total", "", self.failures_total()),
            ("open_defects", "", u64::from(self.open_defects)),
            ("jobs_done", "", self.jobs_done),
        ];
        let oldest = self.oldest_open_minutes;
        rows.extend(oldest.map(|minutes| ("oldest_open_minutes", "", u64::from(minutes))));
        rows
    }

    /// Ausfälle über alle Typen.
    pub fn failures_total(&self) -> u64 {
        self.failures.values().sum()
    }
}

/// `part / whole` in Promille, 0 bei `whole == 0`.
pub(crate) fn permille(part: u64, whole: u64) -> u32 {
    if whole == 0 {
        return 0;
    }
    u32::try_from(part * 1000 / whole).unwrap_or(u32::MAX)
}

/// Ticks in ganzen Minuten, gekappt auf `u32`.
fn whole_minutes(ticks: u64) -> u32 {
    u32::try_from(ticks / SimTime::TICKS_PER_MINUTE).unwrap_or(u32::MAX)
}

/// Mittel Meldung → Behebung je Objekttyp in ganzen Minuten. Nenner sind
/// die Behebungen gemeldeter Defekte (`reported_fixes`), nicht alle
/// Behebungen: Ungemeldete haben keine Reaktionszeit.
pub(crate) fn reaction_mean_minutes(c: &DefectCounters) -> BTreeMap<String, u32> {
    c.reaction_ticks
        .iter()
        .filter_map(|(kind, &sum)| {
            let n = c.reported_fixes.get(kind).copied().filter(|&n| n > 0)?;
            Some((kind.clone(), whole_minutes(sum / n)))
        })
        .collect()
}

/// Instandhaltungs-Kennzahlen am Ende eines Tages (Issue #54, Entwurf 9.1)
/// aus Zählern und Zustand; Auslastung und Verstöße setzt [`MaintenanceLog`].
fn maintenance_metrics(sim: &SimWorld, now: SimTime) -> MaintenanceMetrics {
    let world = sim.world();
    let defects = sim.defects();
    let jobs = sim.craft_jobs();
    let c = &defects.counters;
    let k = &jobs.counters;
    let reaction_mean_minutes = reaction_mean_minutes(c);
    let reaction_max_minutes = c
        .reaction_max_ticks
        .iter()
        .map(|(kind, &ticks)| (kind.clone(), whole_minutes(ticks)))
        .collect();
    let oldest_open_minutes = defects
        .open
        .values()
        .filter_map(|d| d.report.as_ref())
        .map(|r| whole_minutes(now - r.reported_at))
        .max();
    let wear = world.resource::<WearCatalog>();
    let mut below_threshold: BTreeMap<String, u32> = BTreeMap::new();
    for &entity in world.resource::<ObjectIndex>().0.values() {
        let (Some(object), Some(state)) = (
            world.get::<SmartObject>(entity),
            world.get::<ObjectState>(entity),
        ) else {
            continue;
        };
        if state.wear_rng.is_none() {
            continue;
        }
        if wear
            .0
            .get(&object.type_id)
            .is_some_and(|spec| state.condition_milli < spec.failure_below_milli)
        {
            *below_threshold.entry(object.type_id.clone()).or_default() += 1;
        }
    }
    MaintenanceMetrics {
        failures: c.failures.clone(),
        reports: c.reports.clone(),
        fixes: c.fixes.clone(),
        reaction_mean_minutes,
        reaction_max_minutes,
        open_defects: defects.open.len() as u32,
        unreported_defects: defects.open.values().filter(|d| d.is_unreported()).count() as u32,
        oldest_open_minutes,
        open_jobs: jobs.active.len() as u32,
        jobs_ordered: k.ordered,
        jobs_done: k.done,
        jobs_cancelled: k.cancelled,
        call_outs: k.call_outs,
        requeued: k.requeued,
        requeued_unreachable: k.requeued_unreachable,
        assign_expired: k.assign_expired,
        gave_up: k.gave_up,
        stale_cancelled: k.stale_cancelled,
        unpaid: k.unpaid,
        call_out_unpaid: k.call_out_unpaid,
        deferred_for_funds: c.deferred_for_funds,
        quoted_wait_mean_minutes: whole_minutes(
            k.quoted_wait_ticks.checked_div(k.ordered).unwrap_or(0),
        ),
        craftsman_utilization_permille: 0,
        cost_by_payer: k
            .cost_by_payer
            .iter()
            .map(|(payer, cost)| (payer_key(payer), cost.cents()))
            .collect(),
        below_threshold,
        repair_time_violations: 0,
    }
}

/// Erwartung „Reparaturzeit“ (Issue #54, Entwurf 9.2): Jeder gemeldete
/// Defekt mit Behebung in `fixed_in` (`(von, bis]`) ist spätestens
/// `max_hours` nach der Meldung behoben; mit `open_at` zusätzlich jeder zu
/// diesem Zeitpunkt offene gemeldete Defekt nicht älter. Ungemeldete
/// Defekte zählen nicht. Der Tag des Verstoßes ist der Tag, der mit `bis`
/// endet bzw. in dem `open_at` liegt.
pub(crate) fn check_repair_time(
    defects: &Defects,
    jobs: &CraftJobs,
    object_keys: &BTreeMap<ObjectId, String>,
    max_hours: u32,
    (from, to): (SimTime, SimTime),
    open_at: Option<SimTime>,
) -> Vec<Violation> {
    let max = u64::from(max_hours) * SimTime::TICKS_PER_HOUR;
    let mut found = Vec::new();
    let mut check = |d: &Defect, until: SimTime, fixed: bool| {
        let Some(report) = &d.report else {
            return;
        };
        let age = until - report.reported_at;
        if age <= max {
            return;
        }
        let object = object_keys
            .get(&d.object)
            .cloned()
            .unwrap_or_else(|| d.object.to_string());
        let owner = d.owner.as_ref().map_or("kein Konto".into(), payer_key);
        let state = if fixed {
            format!("behoben {}", clock(until))
        } else {
            format!("offen, Auftrag {}", job_state(d, jobs))
        };
        let last = SimTime::from_ticks(until.ticks().saturating_sub(1));
        found.push(Violation {
            day: if fixed {
                last.day() + 1
            } else {
                until.day().max(1)
            },
            at: until,
            agent: None,
            rule: Expectation::RepairTime { max_hours }.rule().into(),
            message: format!(
                "`{object}` ({}, Eigentümer {owner}) gemeldet {}, nach {:.1} h {state} \
                 (erlaubt {max_hours} h)",
                d.type_id,
                clock(report.reported_at),
                age as f64 / SimTime::TICKS_PER_HOUR as f64,
            ),
        });
    };
    for d in defects.closed.values() {
        if let Some(fixed) = d.fixed_at
            && fixed > from
            && fixed <= to
        {
            check(d, fixed, true);
        }
    }
    if let Some(at) = open_at {
        for d in defects.open.values() {
            check(d, at, false);
        }
    }
    found
}

/// Zustand des Auftrags eines offenen Defekts für die Meldung.
fn job_state(d: &Defect, jobs: &CraftJobs) -> String {
    let Some(job) = d.job.and_then(|id| jobs.active.get(&id)) else {
        return match d.retry_at {
            Some(t) => format!("keiner, Neuversuch {}", clock(t)),
            None => "keiner".into(),
        };
    };
    match job.status {
        JobStatus::Queued => format!("{} in der Schlange", job.id.0),
        JobStatus::Assigned { agent, .. } => format!("{} zugeteilt an {agent}", job.id.0),
        JobStatus::Underway { agent, .. } => format!("{} unterwegs mit {agent}", job.id.0),
    }
}

/// Misst die Instandhaltung je Tag und prüft die Erwartung „Reparaturzeit“, an jedem
/// Tagesende für die seit der letzten Prüfung behobenen Defekte (Entwurf 9.2, Kritik 1
/// I11).
pub(crate) struct MaintenanceLog {
    max_hours: Vec<u32>,
    checked: SimTime,
}

impl MaintenanceLog {
    pub(crate) fn new(expectations: &[Expectation], sim: &SimWorld) -> Self {
        let max_hours = expectations.iter().filter_map(|e| match e {
            Expectation::RepairTime { max_hours } => Some(*max_hours),
            _ => None,
        });
        Self {
            max_hours: max_hours.collect(),
            checked: sim.now(),
        }
    }

    /// Verstöße seit der letzten Prüfung; `open` zählt auch noch offene Defekte.
    fn check(&self, ctx: &RunContext, sim: &SimWorld, open: bool) -> Vec<Violation> {
        let now = sim.now();
        let (defects, jobs, since) = (sim.defects(), sim.craft_jobs(), (self.checked, now));
        let open_at = open.then_some(now);
        let limits = self.max_hours.iter();
        limits
            .flat_map(|&max| {
                check_repair_time(defects, jobs, &ctx.object_keys, max, since, open_at)
            })
            .collect()
    }

    /// `utilization_permille`: Auslastung der Handwerker am Tag, der gerade endet.
    pub(crate) fn day_end(
        &mut self,
        ctx: &RunContext,
        sim: &SimWorld,
        utilization_permille: u32,
        violations: &mut Vec<Violation>,
    ) -> MaintenanceMetrics {
        let found = self.check(ctx, sim, false);
        self.checked = sim.now();
        let metrics = MaintenanceMetrics {
            craftsman_utilization_permille: utilization_permille,
            repair_time_violations: found.len() as u32,
            ..maintenance_metrics(sim, sim.now())
        };
        violations.extend(found);
        metrics
    }

    /// Am Laufende zählen offene gemeldete Defekte (9.2), am letzten Tag `last`.
    pub(crate) fn finish(
        &self,
        ctx: &RunContext,
        sim: &SimWorld,
        last: Option<&mut MaintenanceMetrics>,
        violations: &mut Vec<Violation>,
    ) {
        let found = self.check(ctx, sim, true);
        if let Some(last) = last {
            last.repair_time_violations += found.len() as u32;
        }
        violations.extend(found);
    }
}
