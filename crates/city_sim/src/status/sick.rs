//! Krankmeldung (Issue #57): Entscheidung vor der Schicht, ausgefallene
//! Schicht im Tagesplan und Lohnausfall.
//!
//! Über jede Schicht wird genau einmal entschieden, [`SICK_NOTE_LEAD_TICKS`] vor
//! ihrem Beginn. Erreicht ein laufender Effekt dann `sick_leave_from`, meldet
//! sich der Bewohner krank; die Krankmeldung gilt bis zum Ende dieses Effekts,
//! auch wenn seine Intensität sinkt. Eine laufende Schicht bricht nichts ab.
//!
//! Ausnahme: Ein Handwerker mit offenem Auftrag in der eigenen Wohnung geht zur
//! Schicht. Sonst repariert niemand die Heizung, die ihn krank macht. Eine laufende
//! Krankmeldung setzt nur für diese Schicht aus.

use super::{SickLeave, StatusEffects, StatusEventKind, StatusEvents};
use crate::components::Agent;
use crate::day_plan::DayPlans;
use bevy_ecs::prelude::*;
use city_content::{IncomeKind, MIN_SHIFT_GAP_MINUTES, RoleDef, SickPay, StatusEffectDef};
use city_core::calendar::DAYS_PER_WEEK;
use city_core::{AgentId, Money, SimTime, Weekday};
use std::collections::BTreeMap;

/// So lange vor Schichtbeginn fällt die Entscheidung. Das liegt vor dem Wecker
/// (`objects::WAKE_BUFFER_TICKS` plus Weg): Niemand ist schon unterwegs.
pub(crate) const SICK_NOTE_LEAD_TICKS: u64 = 3 * SimTime::TICKS_PER_HOUR;

// Bei mehreren Schichten am Tag (Issue #79) ist die vorige dann schon zu Ende.
const _: () =
    assert!(MIN_SHIFT_GAP_MINUTES as u64 * SimTime::TICKS_PER_MINUTE >= SICK_NOTE_LEAD_TICKS);

/// So viele Spieltage behält [`SickLeave`]. Der Zahltag blickt höchstens sieben
/// Tage zurück.
const KEEP_DAYS: u64 = 14;

/// Ist die Entscheidung über eine Schicht ab `start` im Takt `now` fällig? Das
/// Fenster ist einen Takt lang; jede Schicht trifft es genau einmal.
fn is_due(start: SimTime, now: SimTime) -> bool {
    let left = start.ticks().saturating_sub(now.ticks());
    left <= SICK_NOTE_LEAD_TICKS && left + SimTime::NEEDS_PERIOD > SICK_NOTE_LEAD_TICKS
}

/// Meldet `entity` für die nächste Schicht krank, wenn die Entscheidung jetzt
/// fällig ist: Krank-Block im lebenden Plan, [`SickLeave`], Ereignis. Liefert
/// Agent und Spieltag für den Neubau seines Betriebs. Letzter Schritt des Takts,
/// nach Beginn und Ende von Effekten.
pub(super) fn report_sick(
    world: &mut World,
    entity: Entity,
    catalog: &BTreeMap<String, StatusEffectDef>,
    now: SimTime,
) -> Option<(AgentId, u64)> {
    // Billig zuerst: Die meisten haben keinen Effekt.
    let notes: Vec<(String, f32)> = world
        .get::<StatusEffects>(entity)?
        .active
        .iter()
        .filter(|(id, active)| {
            let from = catalog.get(*id).and_then(|def| def.sick_leave_from);
            from.is_some_and(|from| active.sick_note || active.intensity >= from)
        })
        .map(|(id, active)| (id.clone(), active.intensity))
        .collect();
    let intensity = notes.iter().map(|&(_, i)| i).reduce(f32::max)?;
    let agent = world.get::<Agent>(entity)?.id;
    let plans = world.get::<DayPlans>(entity)?;
    let start = plans.next_shift_start(now).filter(|&s| is_due(s, now))?;
    if crate::craft::has_job_at_home(world, agent, entity) {
        return None;
    }
    let day = start.day();
    let mut plans = world.get_mut::<DayPlans>(entity)?;
    plans.for_day_mut(day)?.call_in_sick();

    let mut effects = world.get_mut::<StatusEffects>(entity)?;
    for (id, _) in &notes {
        if let Some(active) = effects.active.get_mut(id) {
            active.sick_note = true;
        }
    }
    let mut leave = world.get::<SickLeave>(entity).cloned().unwrap_or_default();
    leave.days.insert(day);
    leave.days.retain(|&d| d + KEEP_DAYS > day);
    world.entity_mut(entity).insert(leave);
    world.resource_mut::<StatusEvents>().push(
        now,
        agent,
        StatusEventKind::SickNote { day, intensity },
    );
    Some((agent, day))
}

/// Ist `entity` am Spieltag `day` krankgemeldet?
pub(crate) fn on_sick_leave(world: &World, entity: Entity, day: u64) -> bool {
    world
        .get::<SickLeave>(entity)
        .is_some_and(|leave| leave.days.contains(&day))
}

/// Wochenlohn von `entity` am Zahltag der Spielwoche `week` nach Abzug der
/// krankgemeldeten Schichten der Vorwoche, dazu der Ausfall als Ereignis. Ohne
/// Lohnfortzahlung fehlt je Schicht der gleiche Anteil am Wochenlohn. Rente und
/// Rollen mit Fortzahlung bekommen den vollen Betrag.
pub(crate) fn wage_after_sick_leave(
    world: &World,
    entity: Entity,
    def: &RoleDef,
    week: u64,
) -> (Money, Option<StatusEventKind>) {
    let wage = def.weekly_income();
    // Der Zahltag in Woche 0 hat keine Vorwoche.
    let Some(first) = week.checked_sub(1).map(|w| w * DAYS_PER_WEEK) else {
        return (wage, None);
    };
    if def.income != IncomeKind::Wage || def.sick_pay != SickPay::Unpaid {
        return (wage, None);
    }
    let shifts: Vec<u64> = (first..first + DAYS_PER_WEEK)
        .filter(|&day| def.shift_for(Weekday::from_day_index(day)).is_some())
        .collect();
    let missed = shifts
        .iter()
        .filter(|&&day| on_sick_leave(world, entity, day))
        .count();
    if missed == 0 {
        return (wage, None);
    }
    let amount = wage.fraction(missed as i64, shifts.len() as i64);
    let lost = StatusEventKind::WageLost {
        week,
        days: missed as u32,
        amount,
    };
    (wage - amount, Some(lost))
}

#[cfg(test)]
mod tests;
