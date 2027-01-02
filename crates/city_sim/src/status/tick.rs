//! Verlauf der Status-Effekte im 5-Minuten-Takt (Issue #57): laufende Effekte
//! fortschreiben und beenden, Auslöser zählen, danach über Krankmeldungen
//! entscheiden.
//!
//! Je Agent und Takt gibt es eine Stichprobe ([`Sample`]). Ein Abschnitt
//! zwischen zwei Takten zählt für einen Auslöser und als Schlaf gegen die
//! Erschöpfung nur, wenn die Bedingung an **beiden** Enden gilt; sonst käme ein
//! Effekt bis zu 5 Minuten zu früh. Restdauer und Intensität folgen der
//! Stichprobe am Ende des Abschnitts, auch ob der Agent gerade arbeitet
//! ([`is_working`]). Alle Zähler sind ganze Ticks.

use super::{ActiveStatus, StatusCatalog, StatusEffects, StatusSource, TriggerProgress};
use super::{end_status, hours_to_ticks, set_status};
use crate::ai::{Location, PlaceIndex, agent_is_staff_at, agent_role};
use crate::business::working_at;
use crate::climate::{indoor_temperature, is_asleep};
use crate::components::{Agent, Needs};
use crate::craft::job_places;
use crate::day_plan::DayPlans;
use crate::needs::{agent_rates, need_value_with_gain};
use crate::objects::{ActiveInteraction, ObjectCatalog, over_time_gain};
use crate::scheduler::AgentIndex;
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::{PlaceCategory, StatusEffectDef, StatusEnd, StatusTrigger};
use city_core::{PlaceId, SimTime};
use std::collections::BTreeMap;

/// Länge eines Abschnitts in Ticks.
const PERIOD: u64 = SimTime::NEEDS_PERIOD;

/// Schreibt die Status-Effekte aller Agenten fort (`SimSet::Periodic`, absolute
/// Ticks, nach `AgentId`). Läuft nach dem Raumklima und sieht damit die
/// Temperatur desselben Takts.
pub(crate) fn status_tick(world: &mut World) {
    let now = world.resource::<Clock>().now;
    if !now.is_aligned(PERIOD) || world.resource::<StatusCatalog>().0.is_empty() {
        return;
    }
    crate::trace_span!("status");
    let catalog = world.resource::<StatusCatalog>().0.clone();
    let agents: Vec<Entity> = world.resource::<AgentIndex>().0.values().copied().collect();
    let mut absent = Vec::new();
    for entity in agents {
        tick_agent(world, entity, &catalog, now);
        absent.extend(super::sick::report_sick(world, entity, &catalog, now));
    }
    if !absent.is_empty() {
        // Nach den Betrieben: Der Tick ist für deren Fahrplan abgearbeitet.
        crate::business::staff_absent(world, &absent, now + 1);
    }
}

/// Stichprobe eines Agenten zum Takt.
#[derive(Clone, Copy, Debug)]
struct Sample {
    now: SimTime,
    /// Raum und Temperatur, nur in Innenräumen.
    room: Option<(PlaceId, f32)>,
    asleep: bool,
    /// [`is_working`]; bestimmt nur, solange ein Effekt mit Restdauer läuft.
    working: bool,
}

/// Arbeitet der Agent gerade: in der eigenen Schicht und am Arbeitsplatz? Dazu
/// zählen alle Räume des Betriebs, beim Pendler die Außenwelt und beim Handwerker
/// auch die Einheit seines Auftrags. Wer nur einen Treffpunkt hat
/// (`RoleDef::workplace_place`), arbeitet draußen überall. Der Weg und die Pause zu
/// Hause zählen nicht. Eine Krankmeldung nimmt den Arbeitsblock aus dem Plan.
/// Abgeleitet aus Plan und Ort, kein eigener Zustand.
fn is_working(world: &World, entity: Entity, now: SimTime) -> bool {
    let in_shift = world
        .get::<DayPlans>(entity)
        .is_some_and(|plans| working_at(plans, now));
    let Some(here) = world.get::<Location>(entity).map(|l| l.place) else {
        return false;
    };
    in_shift
        && (agent_is_staff_at(world, entity, here)
            || works_outdoors(world, entity, here)
            || world
                .get::<Agent>(entity)
                .is_some_and(|agent| job_places(world, agent.id).contains(&here)))
}

/// Ist `here` ein Außenort und der Agent in einer Rolle mit Treffpunkt? Der
/// Flaschensammler (Issue #79) arbeitet in allen Außenbereichen, nicht im Kiosk.
fn works_outdoors(world: &World, entity: Entity, here: PlaceId) -> bool {
    agent_role(world, entity).is_some_and(|(_, def)| def.workplace_place.is_some())
        && (world.resource::<PlaceIndex>().meta(here))
            .is_some_and(|m| matches!(m.category, PlaceCategory::Outdoor(_)))
}

/// Wärme am Ort des Agenten nach den Schwellen eines Kälte-Auslösers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Warmth {
    /// Innenraum unter der Auslösetemperatur.
    Cold(PlaceId),
    /// Dazwischen, draußen, in der Außenwelt oder ohne Kälte-Auslöser.
    Neutral,
    /// Innenraum ab der Wärmeschwelle.
    Warm,
}

impl Sample {
    fn warmth(&self, trigger: &StatusTrigger) -> Warmth {
        let StatusTrigger::ColdExposure {
            below_c,
            warm_from_c,
            ..
        } = trigger
        else {
            return Warmth::Neutral;
        };
        match self.room {
            Some((place, temp)) if temp < *below_c => Warmth::Cold(place),
            Some((_, temp)) if temp >= *warm_from_c => Warmth::Warm,
            _ => Warmth::Neutral,
        }
    }
}

fn tick_agent(
    world: &mut World,
    entity: Entity,
    catalog: &BTreeMap<String, StatusEffectDef>,
    now: SimTime,
) {
    let before = world.get::<StatusEffects>(entity).cloned();
    let healing = before.iter().flat_map(|s| s.active.keys()).any(|id| {
        let end = catalog.get(id).map(|def| &def.end);
        matches!(end, Some(StatusEnd::Duration { .. }))
    });
    let asleep = is_asleep(world, entity);
    let sample = Sample {
        now,
        room: world
            .get::<Location>(entity)
            .map(|l| l.place)
            .zip(indoor_temperature(world, entity)),
        asleep,
        working: healing && !asleep && is_working(world, entity, now),
    };
    let mut effects = before.clone().unwrap_or_default();

    let mut ended = Vec::new();
    for (id, active) in &mut effects.active {
        if let Some(def) = catalog.get(id)
            && advance(def, active, &sample)
        {
            ended.push(id.as_str().to_owned());
        }
    }
    // Während ein Effekt läuft, ruht sein Auslöser; endet er jetzt, beginnt mit
    // dieser Stichprobe ein neuer Zähler.
    let mut started = Vec::new();
    for (id, def) in catalog {
        let running = effects.active.contains_key(id) && !ended.contains(id);
        // Alkohol baut der Körper auch währenddessen ab.
        if running && !matches!(def.trigger, StatusTrigger::Alcohol { .. }) {
            continue;
        }
        let old = effects.progress.remove(id).unwrap_or_default();
        let (progress, source) = count(world, entity, &def.trigger, old, &sample);
        if let Some(source) = source.filter(|_| !running) {
            started.push((id, def.intensity.start, source));
        }
        if progress != TriggerProgress::default() {
            effects.progress.insert(id.clone(), progress);
        }
    }

    // Erst den fortgeschriebenen Stand ablegen: `end_status` und `set_status`
    // lesen und schreiben die Komponente selbst.
    if effects == StatusEffects::default() {
        if before.is_some() {
            world.entity_mut(entity).remove::<StatusEffects>();
        }
    } else if before.as_ref() != Some(&effects) {
        world.entity_mut(entity).insert(effects);
    }
    for id in ended {
        end_status(world, entity, &id);
    }
    for (id, intensity, source) in started {
        set_status(world, entity, id, intensity, source);
    }
}

/// Schreibt einen laufenden Effekt um einen Abschnitt fort. `true`, wenn er
/// damit endet.
fn advance(def: &StatusEffectDef, active: &mut ActiveStatus, sample: &Sample) -> bool {
    let slept = active.asleep && sample.asleep;
    active.asleep = sample.asleep;
    // Ein Effekt kann zwischen zwei Takten beginnen: Nur volle Abschnitte zählen.
    if active.since + PERIOD > sample.now {
        return false;
    }
    let warmth = sample.warmth(&def.trigger);
    // Bei der Arbeit: fester Anteil statt der Zuschläge für Wärme und Schlaf.
    let working = match &def.end {
        StatusEnd::Duration {
            working_percent, ..
        } if sample.working => Some(*working_percent),
        _ => None,
    };
    let i = &def.intensity;
    let per_hour = match warmth {
        Warmth::Cold(_) => i.rise_cold,
        Warmth::Neutral => 0.0,
        Warmth::Warm if sample.asleep => -i.fall_warm_asleep,
        Warmth::Warm => -i.fall_warm * working.unwrap_or(100) as f32 / 100.0,
    };
    let share = PERIOD as f32 / SimTime::TICKS_PER_HOUR as f32;
    active.intensity = (active.intensity + per_hour * share).clamp(i.min, 1.0);

    let elapsed = match &def.end {
        // Die Dauer läuft auch in der Kälte weiter: Sonst bliebe jeder krank, bis
        // seine Heizung repariert ist, auch der Handwerker, solange für seine eigene
        // Wohnung kein Auftrag vergeben ist (`sick::report_sick`).
        StatusEnd::Duration {
            warm_percent,
            asleep_percent,
            ..
        } => {
            let base = if warmth == Warmth::Warm {
                *warm_percent
            } else {
                100
            };
            let asleep = if sample.asleep { *asleep_percent } else { 0 };
            let percent = working.map_or(u64::from(base) + u64::from(asleep), u64::from);
            PERIOD * percent / 100
        }
        StatusEnd::Sleep { .. } if slept => PERIOD,
        StatusEnd::Sleep { .. } => 0,
    };
    active.remaining = active.remaining.saturating_sub(elapsed);
    active.remaining == 0
}

/// Zählt einen Auslöser um einen Abschnitt weiter. Dazu die Quelle, wenn der
/// Effekt jetzt ausbricht.
fn count(
    world: &World,
    entity: Entity,
    trigger: &StatusTrigger,
    old: TriggerProgress,
    sample: &Sample,
) -> (TriggerProgress, Option<StatusSource>) {
    let counting = |hours: f32, source: StatusSource| {
        let ticks = old.ticks + if old.sampled { PERIOD } else { 0 };
        let progress = TriggerProgress {
            ticks,
            sampled: true,
        };
        (progress, (ticks >= hours_to_ticks(hours)).then_some(source))
    };
    let pausing = |ticks: u64| {
        let progress = TriggerProgress {
            ticks,
            sampled: false,
        };
        (progress, None)
    };
    match trigger {
        StatusTrigger::ColdExposure {
            hours, recovery, ..
        } => match sample.warmth(trigger) {
            Warmth::Cold(place) => counting(*hours, StatusSource::Cold(place)),
            Warmth::Neutral => pausing(old.ticks),
            Warmth::Warm => {
                let recovered = (PERIOD as f64 * f64::from(*recovery)).round() as u64;
                pausing(old.ticks.saturating_sub(recovered))
            }
        },
        StatusTrigger::LowNeed { need, below, hours } => {
            if need_value(world, entity, need, sample.now).is_some_and(|value| value < *below) {
                counting(*hours, StatusSource::LowNeed)
            } else {
                pausing(0)
            }
        }
        StatusTrigger::Alcohol { .. } => {
            let ticks = old.ticks.saturating_sub(PERIOD);
            if ticks > 0 {
                return (TriggerProgress { ticks, ..old }, None);
            }
            let source = old.sampled.then_some(StatusSource::Alcohol);
            (TriggerProgress::default(), source)
        }
    }
}

/// Wert eines Bedürfnisses jetzt, mit den Raten und Gewinnen des Agenten. Liest
/// nur: Ein Fortschreiben im Takt würde die Rundung aller Läufe ändern.
fn need_value(world: &World, entity: Entity, need: &str, now: SimTime) -> Option<f32> {
    let interactions = &world.resource::<ObjectCatalog>().interactions;
    let gain = world
        .get::<ActiveInteraction>(entity)
        .and_then(|a| interactions.get(&a.interaction_id))
        .map_or(0.0, |i| over_time_gain(i, need));
    need_value_with_gain(
        world.get::<Needs>(entity)?,
        need,
        now,
        &agent_rates(world, entity),
        gain,
    )
}

#[cfg(test)]
mod alcohol_tests;
#[cfg(test)]
mod tests;
