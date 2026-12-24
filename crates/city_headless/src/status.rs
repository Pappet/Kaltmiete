//! Krankmeldungen in den Erwartungen (Issue #57): Wer krankgemeldet ist, muss
//! an dem Tag nicht arbeiten, und ein Laden ohne verfügbares Personal muss nicht
//! öffnen. Gelesen aus den Ereignissen der Status-Effekte.

use crate::Resident;
use city_content::Registry;
use city_core::{AgentId, PlaceId, Weekday};
use city_sim::{StatusEvent, StatusEventKind};
use std::collections::{BTreeMap, BTreeSet};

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
/// Laden, in dem niemand arbeitet, ist nicht entschuldigt.
pub(crate) fn all_staff_sick(
    registry: &Registry,
    residents: &BTreeMap<AgentId, Resident>,
    sick: &SickDays,
    room: PlaceId,
    day: u64,
) -> bool {
    let weekday = Weekday::from_day_index(day);
    let mut staff = residents
        .iter()
        .filter(|(_, r)| {
            let role = r.role.as_ref().and_then(|role| registry.roles.get(role));
            r.workplace.contains(&room) && role.is_some_and(|d| d.shift_for(weekday).is_some())
        })
        .map(|(&id, _)| sick.contains(&(id, day)))
        .peekable();
    staff.peek().is_some() && staff.all(|sick| sick)
}
