//! Status-Effekte im Report (Issue #57).
//!
//! - **Erwartungen:** Wer krankgemeldet ist, muss an dem Tag nicht arbeiten, und
//!   ein Laden ohne verfügbares Personal muss nicht öffnen ([`sick_days`],
//!   [`all_staff_sick`]).
//! - **Kennzahlen** je Tag ([`StatusMetrics`]): Fälle, Dauer, Krankmeldungen und
//!   Lohnausfall aus den Ereignissen; wer am Tagesende krank ist, aus dem Zustand,
//!   denn ein Wegzug beendet einen Effekt ohne Ereignis.

use crate::Resident;
use city_content::Registry;
use city_core::{AgentId, HouseholdId, Money, PlaceId, SimTime, Weekday};
use city_sim::scheduler::AgentIndex;
use city_sim::{SimWorld, StatusEffects, StatusEvent, StatusEventKind};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Status-Effekte eines Spieltags über alle Bewohner. Schlüssel ist die ID des
/// Effekts (`cold`, `exhaustion`), bei den Krankmeldungen die Rolle; Einträge gibt
/// es nur mit mindestens einem Fall.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct StatusMetrics {
    /// An diesem Tag begonnene Fälle.
    pub started: BTreeMap<String, u32>,
    /// Betroffene am Tagesende.
    pub active: BTreeMap<String, u32>,
    /// Mittlere und größte Dauer der seit dem Start beendeten Fälle in
    /// Spielstunden, vom Beginn bis zum Ende des Effekts.
    pub mean_hours: BTreeMap<String, f64>,
    pub max_hours: BTreeMap<String, f64>,
    /// An diesem Tag wegen Krankmeldung ausgefallene Schichten.
    pub sick_shifts: BTreeMap<String, u32>,
    /// An diesem Tag wegen Krankmeldungen nicht gezahlter Lohn.
    pub lost_wages: Money,
}

impl StatusMetrics {
    /// Zeilen für den CSV-Report: Kennzahl, Schlüssel, Wert. Der Lohnausfall steht
    /// immer da, alles andere nur mit Einträgen.
    pub(crate) fn csv_rows(&self) -> Vec<(&'static str, &str, String)> {
        let mut rows = Vec::new();
        for (metric, counts) in [
            ("status_faelle", &self.started),
            ("status_aktiv", &self.active),
        ] {
            rows.extend(counts.iter().map(|(k, n)| (metric, &**k, n.to_string())));
        }
        for (metric, hours) in [
            ("status_dauer_mittel_h", &self.mean_hours),
            ("status_dauer_max_h", &self.max_hours),
        ] {
            rows.extend(hours.iter().map(|(k, h)| (metric, &**k, format!("{h:.1}"))));
        }
        for (role, n) in &self.sick_shifts {
            rows.push(("krankmeldungstage", role, n.to_string()));
        }
        let lost = self.lost_wages.cents().to_string();
        rows.push(("lohnausfall_cent", "", lost));
        rows
    }
}

/// Laufende Effekte der Bewohner jetzt, je Effekt.
pub(crate) fn active_cases(
    sim: &SimWorld,
    residents: &BTreeMap<AgentId, Resident>,
) -> BTreeMap<String, u32> {
    let world = sim.world();
    let mut out = BTreeMap::new();
    for (id, &entity) in &world.resource::<AgentIndex>().0 {
        if !residents.contains_key(id) {
            continue;
        }
        for status in world
            .get::<StatusEffects>(entity)
            .into_iter()
            .flat_map(|effects| effects.active.keys())
        {
            *out.entry(status.clone()).or_default() += 1;
        }
    }
    out
}

/// Kennzahlen des Spieltags `day` (0-basiert) aus allen Ereignissen vom Start bis
/// zu seinem Ende und den dann laufenden Effekten `active`. Eine Krankmeldung
/// zählt am Tag der Schicht; gemeldet wird sie Stunden vorher, womöglich schon am
/// Vortag. Der Lohnausfall zählt am Zahltag.
pub(crate) fn metrics(
    events: &[StatusEvent],
    active: BTreeMap<String, u32>,
    residents: &BTreeMap<AgentId, Resident>,
    day: u64,
) -> StatusMetrics {
    let mut m = StatusMetrics {
        active,
        ..Default::default()
    };
    // Beendete Fälle: Anzahl, Summe und größte Dauer in Ticks.
    let mut ended: BTreeMap<&str, (u64, u64, u64)> = BTreeMap::new();
    for e in events {
        let Some(resident) = residents.get(&e.agent) else {
            continue;
        };
        let today = e.at.day() == day;
        match &e.kind {
            StatusEventKind::Started { status, .. } if today => {
                *m.started.entry(status.clone()).or_default() += 1;
            }
            StatusEventKind::Ended { status, since } => {
                let ticks = e.at - *since;
                let (n, sum, max) = ended.entry(status).or_default();
                *n += 1;
                *sum += ticks;
                *max = ticks.max(*max);
            }
            StatusEventKind::SickNote { day: shift, .. } if *shift == day => {
                // Ohne Rolle gibt es keine Schicht und keine Krankmeldung.
                let role = resident.role.clone().unwrap_or_default();
                *m.sick_shifts.entry(role).or_default() += 1;
            }
            StatusEventKind::WageLost { amount, .. } if today => {
                m.lost_wages += *amount;
            }
            _ => {}
        }
    }
    let hours = |ticks: u64| ticks as f64 / SimTime::TICKS_PER_HOUR as f64;
    for (status, (n, sum, max)) in ended {
        m.mean_hours.insert(status.into(), hours(sum) / n as f64);
        m.max_hours.insert(status.into(), hours(max));
    }
    m
}

/// Krankgemeldete Schichten: Agent und Spieltag (0-basiert).
pub(crate) type SickDays = BTreeSet<(AgentId, u64)>;

pub(crate) fn sick_days(events: &[StatusEvent]) -> SickDays {
    events
        .iter()
        .filter_map(|e| match e.kind {
            StatusEventKind::SickNote { day, .. } => Some((e.agent, day)),
            _ => None,
        })
        .collect()
}

/// Sind am Spieltag `day` alle krankgemeldet, die in der Einheit des Raums
/// `room` arbeiten und an dem Tag Schicht haben? `false` ohne Personal: Ein
/// Laden, in dem niemand arbeitet, ist nicht entschuldigt. Wer da schon weggezogen
/// ist (`departures`), hat keine Schicht mehr.
pub(crate) fn all_staff_sick(
    registry: &Registry,
    residents: &BTreeMap<AgentId, Resident>,
    sick: &SickDays,
    departures: &BTreeMap<HouseholdId, SimTime>,
    room: PlaceId,
    day: u64,
) -> bool {
    let weekday = Weekday::from_day_index(day);
    let mut staff = residents
        .iter()
        .filter(|(_, r)| {
            let role = r.role.as_ref().and_then(|role| registry.roles.get(role));
            let departure = r.household.and_then(|h| departures.get(&h));
            r.workplace.contains(&room)
                && role.is_some_and(|d| d.shift_for(weekday).is_some())
                && departure.is_none_or(|left| left.day() >= day)
        })
        .map(|(&id, _)| sick.contains(&(id, day)))
        .peekable();
    staff.peek().is_some() && staff.all(|sick| sick)
}
