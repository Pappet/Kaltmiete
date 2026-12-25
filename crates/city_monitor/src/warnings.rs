//! Warnungen: was im Viertel schiefläuft, mit Beginn und Ende.
//!
//! Zustände (alter Mangel, Betrieb im Minus, …) prüft [`conditions`] auf dem
//! Raster der Abtastung, Einzelereignisse (Reservierung verfallen, Pfad nicht
//! gefunden) trägt die Aufzeichnung ein. Weil nur das Raster zählt, hängt die
//! Liste nicht von Tempo und Schrittweite ab. Die Bedingungen selbst rechnen
//! ohne Welt.
//!
//! Die Schwellen sind die der Szenarien (`TaskDuration`, `CriticalNeeds`).
//! Sie steuern keine Simulation und stehen deshalb hier statt im Content.

use crate::buildings::{UnitRef, unit_of_object};
use crate::economy::{business_name, conservation};
use crate::history::{History, NeedSample, TaskBar, TaskPhaseKind};
use crate::views::{agent_name, day_clock, departed, object_label, placed_object_keys};
use city_content::Registry;
use city_core::{AgentId, Money, ObjectId, SimTime};
use city_sim::maintenance::{Defect, UnitIndex};
use city_sim::scheduler::AgentIndex;
use city_sim::{AbortReason, AccountId, Ledger, ObjectCatalog, SimWorld, TaskCatalog};
use std::cmp::Reverse;
use std::collections::BTreeMap;

/// So lange darf ein Task ohne seinen Weg dauern.
pub const TASK_MINUTES: u64 = 60;
/// Tasks mit einem dieser Tags dürfen länger dauern.
pub const LONG_TASK_TAGS: [&str; 2] = ["sleep", "work"];
/// Unter diesem Wert ist ein Bedürfnis kritisch.
pub const NEED_BELOW: f32 = 10.0;
/// Ab dieser Dauer ist ein Bedürfnis dauerhaft kritisch.
pub const NEED_MINUTES: u64 = 120;
/// Nur diese Bedürfnisse warnen.
pub const WATCHED_NEEDS: [&str; 5] = ["hunger", "thirst", "energy", "bladder", "hygiene"];
/// Ein Mangel, der älter ist, warnt. Gezählt ab dem Ausfall.
pub const DEFECT_DAYS: u64 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WarningKind {
    TaskTooLong,
    NeedCritical,
    /// Einzelereignis.
    ReservationExpired,
    /// Einzelereignis: Ein begonnener Task hat seinen Weg verloren.
    PathNotFound,
    OldDefect,
    BusinessNegative,
    MoneyNotConserved,
}

impl WarningKind {
    pub const ALL: [WarningKind; 7] = [
        WarningKind::TaskTooLong,
        WarningKind::NeedCritical,
        WarningKind::ReservationExpired,
        WarningKind::PathNotFound,
        WarningKind::OldDefect,
        WarningKind::BusinessNegative,
        WarningKind::MoneyNotConserved,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            WarningKind::TaskTooLong => "Task zu lang",
            WarningKind::NeedCritical => "Bedürfnis dauerhaft kritisch",
            WarningKind::ReservationExpired => "Reservierung verfallen",
            WarningKind::PathNotFound => "Pfad nicht gefunden",
            WarningKind::OldDefect => "Mangel älter als drei Tage",
            WarningKind::BusinessNegative => "Betrieb im Minus",
            WarningKind::MoneyNotConserved => "Geld-Erhaltung verletzt",
        }
    }
}

/// Wen oder was eine Warnung betrifft.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Subject {
    Agent(AgentId),
    Object(ObjectId),
    Account(AccountId),
    /// Das ganze Viertel.
    District,
}

/// Woran eine Warnung über mehrere Prüfungen wiedererkannt wird.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct WarningKey {
    pub kind: WarningKind,
    pub subject: Subject,
    /// Unterscheidet Warnungen einer Art am selben Gegenstand: Bedürfnis,
    /// Task mit Starttick oder Defekt-ID, sonst leer.
    pub topic: String,
}

/// Ein gerade zutreffender Zustand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    pub since: SimTime,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    pub key: WarningKey,
    /// Beginn des Zustands: Taskbeginn, Ausfall, erste Messung.
    pub since: SimTime,
    /// Zeitpunkt der Warnung.
    pub raised: SimTime,
    /// `None`, solange aktiv. Einzelereignisse enden sofort.
    pub ended: Option<SimTime>,
    /// Ohne Bewohner und Objekt; die nennt [`warning_rows`].
    pub text: String,
}

/// Alle Warnungen des Laufs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WarningLog {
    active: BTreeMap<WarningKey, Warning>,
    /// In der Reihenfolge ihres Endes.
    closed: Vec<Warning>,
}

/// Zähler für Reiter und Kopfzeile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WarningCounts {
    pub active: usize,
    /// Aktive und vergangene.
    pub total: usize,
    /// Die Geld-Erhaltung ist gerade verletzt.
    pub money_broken: bool,
}

impl WarningLog {
    /// Gleicht die aktiven Warnungen mit den Zuständen um `now` ab: Neue
    /// beginnen, fehlende enden, bleibende behalten Beginn und Zeitpunkt.
    pub fn update(&mut self, now: SimTime, conditions: BTreeMap<WarningKey, Condition>) {
        let gone = self
            .active
            .extract_if(.., |key, _| !conditions.contains_key(key));
        self.closed.extend(gone.map(|(_, warning)| Warning {
            ended: Some(now),
            ..warning
        }));
        for (key, Condition { since, text }) in conditions {
            let warning = self.active.entry(key.clone()).or_insert(Warning {
                key,
                since,
                raised: now,
                ended: None,
                text: String::new(),
            });
            warning.text = text;
        }
    }

    /// Trägt den Abbruch eines Tasks ein, wenn sein Grund eine Warnung ist.
    pub(crate) fn record_abort(
        &mut self,
        at: SimTime,
        agent: AgentId,
        task_id: &str,
        reason: AbortReason,
    ) {
        let kind = match reason {
            AbortReason::ReservationExpired => WarningKind::ReservationExpired,
            AbortReason::Unreachable => WarningKind::PathNotFound,
            _ => return,
        };
        self.closed.push(Warning {
            key: WarningKey {
                kind,
                subject: Subject::Agent(agent),
                topic: task_id.to_owned(),
            },
            since: at,
            raised: at,
            ended: Some(at),
            text: format!("`{task_id}` abgebrochen: {}", reason.as_str()),
        });
    }

    pub fn counts(&self) -> WarningCounts {
        let mut active = self.active.keys();
        WarningCounts {
            active: self.active.len(),
            total: self.active.len() + self.closed.len(),
            money_broken: active.any(|k| k.kind == WarningKind::MoneyNotConserved),
        }
    }
}

// ---------------------------------------------------------------------------
// Kern ohne Welt
// ---------------------------------------------------------------------------

/// Bisherige Dauer eines Tasks in Ticks ohne seine Wege.
fn ticks_without_travel(bar: &TaskBar, now: SimTime) -> u64 {
    let travel = bar
        .phases
        .iter()
        .filter(|p| p.kind == TaskPhaseKind::Travel)
        .map(|p| p.end.unwrap_or(now) - p.start)
        .sum();
    (bar.end.unwrap_or(now) - bar.start).saturating_sub(travel)
}

/// Läuft ein Task ohne Weg länger als [`TASK_MINUTES`], ohne es nach seinen
/// Tags zu dürfen?
pub fn task_too_long(bar: &TaskBar, tags: &[String], now: SimTime) -> bool {
    bar.end.is_none()
        && ticks_without_travel(bar, now) > TASK_MINUTES * SimTime::TICKS_PER_MINUTE
        && !tags.iter().any(|t| LONG_TASK_TAGS.contains(&t.as_str()))
}

/// Erste Messung der Strähne unter [`NEED_BELOW`], die bis zur letzten
/// Messung reicht, sobald sie [`NEED_MINUTES`] umspannt.
pub fn critical_since(samples: &[NeedSample], need: &str) -> Option<SimTime> {
    let last = samples.last()?.at;
    let critical = |s: &&NeedSample| s.values.get(need).is_some_and(|&v| v < NEED_BELOW);
    let first = samples.iter().rev().take_while(critical).last()?.at;
    (last - first >= NEED_MINUTES * SimTime::TICKS_PER_MINUTE).then_some(first)
}

/// Ist ein offener Mangel älter als [`DEFECT_DAYS`]?
pub fn defect_too_old(defect: &Defect, now: SimTime) -> bool {
    defect.fixed_at.is_none() && now - defect.failed_at > DEFECT_DAYS * SimTime::TICKS_PER_DAY
}

/// Zusatz zum Text eines alten Mangels, den niemand gemeldet hat. `reporter`:
/// In der Einheit wohnt oder arbeitet jemand.
pub fn report_note(defect: &Defect, reporter: bool) -> &'static str {
    match (&defect.report, reporter) {
        (Some(_), _) => "",
        (None, true) => ", nicht gemeldet",
        (None, false) => ", niemand kann melden",
    }
}

/// Betriebskonten unter 0.
pub fn negative_businesses(ledger: &Ledger) -> Vec<(AccountId, Money)> {
    ledger
        .accounts()
        .filter(|(id, account)| {
            matches!(id, AccountId::Business(_)) && account.balance < Money::ZERO
        })
        .map(|(id, account)| (id.clone(), account.balance))
        .collect()
}

// ---------------------------------------------------------------------------
// Aus der Welt
// ---------------------------------------------------------------------------

/// Tags eines Tasks. Der Katalog der zusammengesetzten Tasks geht vor: Der
/// erste Schritt eines Handwerkerauftrags hat selbst kein `work`.
pub(crate) fn task_tags<'a>(sim: &'a SimWorld, bar: &TaskBar) -> &'a [String] {
    let world = sim.world();
    if let Some(spec) = world.resource::<TaskCatalog>().tasks.get(&bar.task_id) {
        return &spec.def.allowed_in;
    }
    let interactions = &world.resource::<ObjectCatalog>().interactions;
    interactions
        .get(&bar.interaction)
        .map_or(&[], |i| i.tags.as_slice())
}

/// Alle jetzt zutreffenden Zustände. Erwartet in `history` die Bedürfnisse
/// dieses Rasterpunkts.
pub fn conditions(sim: &SimWorld, history: &History) -> BTreeMap<WarningKey, Condition> {
    let now = sim.now();
    let mut found = BTreeMap::new();
    let mut add = |kind, subject, topic, since, text| {
        let key = WarningKey {
            kind,
            subject,
            topic,
        };
        found.insert(key, Condition { since, text });
    };
    // Nur lebende Bewohner: Wer wegzieht, hinterlässt in der Aufzeichnung
    // einen Task ohne Ende.
    let player = sim.player();
    for &id in sim.world().resource::<AgentIndex>().0.keys() {
        // Der Spieler zählt nicht als Bewohner; um ihn kümmert sich niemand.
        if player == Some(id) {
            continue;
        }
        let Some(agent) = history.agents.get(&id) else {
            continue;
        };
        if let Some(bar) = agent.tasks.last()
            && task_too_long(bar, task_tags(sim, bar), now)
        {
            let minutes = ticks_without_travel(bar, now).div_ceil(SimTime::TICKS_PER_MINUTE);
            add(
                WarningKind::TaskTooLong,
                Subject::Agent(id),
                format!("{}@{}", bar.task_id, bar.start.ticks()),
                bar.start,
                format!(
                    "`{}` dauert ohne Weg schon {minutes} min (erlaubt {TASK_MINUTES} min)",
                    bar.task_id
                ),
            );
        }
        for need in WATCHED_NEEDS {
            if let Some(since) = critical_since(&agent.needs, need) {
                let minutes = (now - since) / SimTime::TICKS_PER_MINUTE;
                add(
                    WarningKind::NeedCritical,
                    Subject::Agent(id),
                    need.to_owned(),
                    since,
                    format!("{need} seit {minutes} min unter {NEED_BELOW}"),
                );
            }
        }
    }
    let units = sim.world().resource::<UnitIndex>();
    for defect in sim.defects().open.values() {
        if defect_too_old(defect, now) {
            let reporter = units.unit_of(defect.place);
            let reporter = reporter.is_some_and(|nr| units.with_reporter.contains(&nr));
            let report = report_note(defect, reporter);
            add(
                WarningKind::OldDefect,
                Subject::Object(defect.object),
                defect.id.0.to_string(),
                defect.failed_at,
                format!(
                    "kaputt seit {}, länger als {DEFECT_DAYS} Tage{report}",
                    day_clock(defect.failed_at)
                ),
            );
        }
    }
    for (account, balance) in negative_businesses(sim.ledger()) {
        add(
            WarningKind::BusinessNegative,
            Subject::Account(account),
            String::new(),
            now,
            format!("Kontostand {balance}"),
        );
    }
    let money = conservation(sim.ledger());
    if !money.ok() {
        add(
            WarningKind::MoneyNotConserved,
            Subject::District,
            String::new(),
            now,
            format!("Abweichung {:+} Cent", money.gap.cents()),
        );
    }
    found
}

/// Eine Warnung, wie das Fenster sie zeigt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WarningRow {
    pub kind: WarningKind,
    pub subject: Subject,
    pub subject_name: String,
    pub since: SimTime,
    pub raised: SimTime,
    pub ended: Option<SimTime>,
    pub text: String,
    /// Einheit des Objekts, als Sprungziel.
    pub unit: Option<UnitRef>,
}

/// Wohin ein Klick auf eine Warnung führt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Jump {
    Agent(AgentId),
    Unit(UnitRef),
    Economy,
}

impl Jump {
    /// Welchen Tag das Fenster nach dem Sprung zeigt, wenn vorher `shown`
    /// gewählt war (`None`: der laufende). Eine Geld-Warnung gilt jetzt; der
    /// Stand eines früheren Tages kann noch in Ordnung sein.
    pub fn day_after(&self, shown: Option<u64>) -> Option<u64> {
        match self {
            Jump::Economy => None,
            Jump::Agent(_) | Jump::Unit(_) => shown,
        }
    }
}

/// Sprungziel einer Warnung, auch zu einem weggezogenen Bewohner; `None` für
/// einen, den die Aufzeichnung nicht kennt, und für ein Objekt ohne Einheit.
pub fn jump_target(sim: &SimWorld, history: &History, row: &WarningRow) -> Option<Jump> {
    match &row.subject {
        Subject::Agent(id) => {
            let here = sim.world().resource::<AgentIndex>().0.contains_key(id);
            (here || departed(history, *id).is_some()).then_some(Jump::Agent(*id))
        }
        Subject::Object(_) => row.unit.clone().map(Jump::Unit),
        Subject::Account(_) | Subject::District => Some(Jump::Economy),
    }
}

/// Warnungen einer Art oder alle: aktive zuerst (älteste oben), dann
/// vergangene (zuletzt beendete oben).
pub fn warning_rows(
    sim: &SimWorld,
    registry: &Registry,
    log: &WarningLog,
    kind: Option<WarningKind>,
) -> Vec<WarningRow> {
    warning_rows_named(sim, registry, log, kind, &|id| agent_name(sim, id))
}

/// Wie [`warning_rows`], mit eigenen Namen der Bewohner: Das Fenster nimmt
/// [`crate::views::known_name`], damit ein Weggezogener seinen behält.
pub fn warning_rows_named(
    sim: &SimWorld,
    registry: &Registry,
    log: &WarningLog,
    kind: Option<WarningKind>,
    agent_name: &dyn Fn(AgentId) -> String,
) -> Vec<WarningRow> {
    let mut active: Vec<&Warning> = log.active.values().collect();
    active.sort_by_key(|w| (w.since, w.raised));
    let mut closed: Vec<&Warning> = log.closed.iter().collect();
    closed.sort_by_key(|w| Reverse((w.ended, w.raised)));
    let keys = placed_object_keys(sim, registry);
    active
        .into_iter()
        .chain(closed)
        .filter(|w| kind.is_none_or(|k| w.key.kind == k))
        .map(|w| {
            let subject = w.key.subject.clone();
            let (subject_name, unit) = match &subject {
                Subject::Agent(id) => (agent_name(*id), None),
                Subject::Object(id) => (
                    object_label(sim, registry, &keys, *id),
                    unit_of_object(sim, *id),
                ),
                Subject::Account(id) => (business_name(sim, registry, id), None),
                Subject::District => ("Viertel".into(), None),
            };
            WarningRow {
                kind: w.key.kind,
                subject,
                subject_name,
                since: w.since,
                raised: w.raised,
                ended: w.ended,
                text: w.text.clone(),
                unit,
            }
        })
        .collect()
}
