//! Zufriedenheit der Mieter und Mietminderung (Issue #56, Notiz 0047).
//!
//! Jedes laufende Mietverhältnis hat einen Wert von 0 bis 100 Punkten
//! ([`TenantSatisfaction`], gerechnet in Tausendsteln). [`satisfaction_tick`]
//! bewertet es einmal am Tag zwischen 04:00 und 05:15, gestaffelt wie der
//! Tagesverschleiß. Drei Teilfaktoren ergeben gewichtet ein Ziel, und der Wert
//! läuft mit begrenztem Tagesschritt darauf zu:
//!
//! - **Pflichtobjekte:** Anteil der letzten 24 Stunden, in dem keines der
//!   Wohnung defekt war. Es zählt der schlechteste Fall, nicht der Anteil der
//!   Objekte: Ein vernachlässigter Mangel soll allein genügen.
//! - **Temperatur:** Minuten je Kopf wach in Räumen unter der Komfortgrenze.
//! - **Reaktionszeit:** ältester gemeldeter Mangel, auch an Objekten, die keine
//!   Pflichtobjekte sind; behobene zählen einige Tage nach.
//!
//! Der Spieler hat keinen Wert: Ob er unzufrieden ist und kündigt, entscheidet er
//! selbst (Notiz 0050). Die Mietminderung gilt für ihn wie für alle.
//!
//! `low_days` zählt die Bewertungen in Folge unter der Schwelle. Sind es genug,
//! kündigt der Mieter ([`rent::give_notice`]) und zieht nach der Frist um 08:00
//! über den Miettakt aus. Eine Reparatur nach der Kündigung ändert daran nichts.
//!
//! Die Mietminderung rechnet [`reduction`] bei der Fälligkeit aus den Defekten;
//! gespeichert wird sie nur mit der Belastung (`rent::Charge`).
//!
//! Im Hash steht nur [`Satisfaction`]. Regeln und Pflichtobjekte
//! ([`SatisfactionRules`], [`RequiredObjects`]) kommen aus dem Content, die
//! Teilfaktoren ([`SatisfactionDetails`]) sind Debug-Daten.

use crate::climate::ClimateExposure;
use crate::determinism::StateHasher;
use crate::maintenance::{Defect, Defects, UnitKey, WEAR_SLOTS, daily_wear_slot};
use crate::population::Households;
use crate::rent::{self, Contracts};
use crate::scheduler::AgentIndex;
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::{Registry, SatisfactionBalance};
use city_core::{ContractId, HouseholdId, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ops::Range;

pub(crate) mod reduction;

/// Ein Punkt in Tausendsteln.
const POINT: u32 = 1_000;
/// Ein Teilfaktor ohne Abzug.
const FULL: u32 = 100 * POINT;

/// Zufriedenheit eines Mietverhältnisses, im Hash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TenantSatisfaction {
    /// Wert in Tausendsteln eines Punkts, 0..=100_000.
    pub value_milli: u32,
    /// Bewertungen in Folge unter `notice_below`.
    pub low_days: u32,
    /// Summe von `ClimateExposure::cool_awake_ticks` der Mitglieder bei der
    /// letzten Bewertung; die nächste zählt nur, was dazukam.
    pub cool_seen: u64,
}

/// Zufriedenheit je laufendem Vertrag außer dem des Spielers. Ein Eintrag entsteht
/// am ersten Morgen des Vertrags und verschwindet mit ihm ([`forget`]).
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Satisfaction(pub BTreeMap<ContractId, TenantSatisfaction>);

impl Satisfaction {
    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.0.len() as u64);
        for (id, tenant) in &self.0 {
            h.write_u64(u64::from(id.raw()));
            h.write_u64(u64::from(tenant.value_milli));
            h.write_u64(u64::from(tenant.low_days));
            h.write_u64(tenant.cool_seen);
        }
    }
}

/// Teilfaktoren einer Bewertung in Tausendsteln eines Punkts, 0..=100_000.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SatisfactionParts {
    pub at: SimTime,
    /// Funktionierende Pflichtobjekte.
    pub objects: u32,
    /// Raumtemperatur in der Wachzeit.
    pub temperature: u32,
    /// Reaktionszeit auf gemeldete Mängel.
    pub reaction: u32,
    /// Gewichtetes Mittel der drei, auf das der Wert zuläuft.
    pub target: u32,
    /// Minuten wach unter der Komfortgrenze seit der letzten Bewertung, je Kopf.
    pub cool_minutes_per_head: u32,
}

/// Letzte Bewertung je Vertrag, für Monitor und Report. Debug-Daten: weder im
/// Hash noch im Speicherstand, nach dem Laden also leer bis zum nächsten Morgen.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct SatisfactionDetails(pub BTreeMap<ContractId, SatisfactionParts>);

/// Regeln aus `balance.satisfaction` und `balance.rent_reduction`, nicht im
/// Hash. Die Sätze der Minderung stehen in [`RequiredObjects`].
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SatisfactionRules {
    pub balance: SatisfactionBalance,
    /// Ab diesem Tag mindert ein Mangel die Miete, der Meldetag ist Tag 1.
    pub reduction_from_day: u32,
}

impl SatisfactionRules {
    pub fn from_registry(registry: &Registry) -> Self {
        Self {
            balance: registry.balance.satisfaction,
            reduction_from_day: registry.balance.rent_reduction.from_day,
        }
    }
}

/// Pflichtobjekte: Objekttyp → Mietminderung in Prozent der Kaltmiete. Beim
/// Erzeugen der Welt aus `balance.rent_reduction` und den Tags der Objekttypen
/// gebaut, nicht im Hash. Ein Typ steht genau dann darin, wenn er eines der
/// Tags trägt; bei mehreren gilt der höchste Satz.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct RequiredObjects(pub BTreeMap<String, u32>);

impl RequiredObjects {
    pub fn from_registry(registry: &Registry) -> Self {
        let required = &registry.balance.rent_reduction.required;
        Self(
            registry
                .objects
                .values()
                .filter_map(|ty| {
                    let percent = ty.tags.iter().filter_map(|tag| required.get(tag)).max()?;
                    Some((ty.id.clone(), *percent))
                })
                .collect(),
        )
    }
}

/// Legt alle Ressourcen dieses Moduls an.
pub(crate) fn init(world: &mut World, registry: &Registry) {
    world.insert_resource(Satisfaction::default());
    world.insert_resource(SatisfactionDetails::default());
    world.insert_resource(SatisfactionRules::from_registry(registry));
    world.insert_resource(RequiredObjects::from_registry(registry));
}

/// Der Vertrag `id` ist beendet: Seine Zufriedenheit entfällt.
pub(crate) fn forget(world: &mut World, id: ContractId) {
    world.resource_mut::<Satisfaction>().0.remove(&id);
    world.resource_mut::<SatisfactionDetails>().0.remove(&id);
}

/// Staffel, in der ein Vertrag bewertet wird (wie `maintenance::wear_slot`).
fn slot_of(id: ContractId) -> usize {
    (id.raw() % WEAR_SLOTS as u32) as usize
}

/// Bewertet die Verträge der Staffel von `now`, nach `ContractId`. Ein Vertrag
/// ohne Eintrag bekommt den Startwert und wird erst am nächsten Tag bewertet,
/// damit jede Bewertung 24 Stunden abdeckt. Wer zum `notice_after_days`-ten Mal
/// in Folge unter der Schwelle liegt, kündigt, sofern nicht schon ein Auszug
/// feststeht.
pub fn satisfaction_tick(world: &mut World) {
    let now = world.resource::<Clock>().now;
    let Some(slot) = daily_wear_slot(now) else {
        return;
    };
    crate::trace_span!("satisfaction_tick");
    let contracts = &world.resource::<Contracts>().active;
    debug_assert!(
        world
            .resource::<Satisfaction>()
            .0
            .keys()
            .all(|id| contracts.contains_key(id)),
        "Zufriedenheit ohne laufenden Vertrag"
    );
    // Für den Spieler kündigt niemand.
    let player = crate::player::household_of_player(world);
    let due: Vec<(ContractId, HouseholdId, UnitKey, SimTime)> = contracts
        .values()
        .filter(|c| slot_of(c.id) == slot && player != Some(c.tenant))
        .map(|c| (c.id, c.tenant, c.unit.clone(), c.start))
        .collect();
    for (id, tenant, unit, start) in due {
        assess(world, id, tenant, (&unit, start), now);
    }
}

/// Bewertet einen Vertrag oder legt seinen Eintrag an; kündigt gegebenenfalls. `start` ist der
/// Beginn des Vertrags über `unit`.
fn assess(
    world: &mut World,
    id: ContractId,
    tenant: HouseholdId,
    (unit, start): (&UnitKey, SimTime),
    now: SimTime,
) {
    let rules = world.resource::<SatisfactionRules>().balance;
    let (cool_seen, heads) = cool_awake(world, tenant);
    let Some(last) = world.resource::<Satisfaction>().0.get(&id) else {
        let entry = TenantSatisfaction {
            value_milli: rules.start * POINT,
            low_days: 0,
            cool_seen,
        };
        world.resource_mut::<Satisfaction>().0.insert(id, entry);
        return;
    };
    let (defects, required) = (
        world.resource::<Defects>(),
        world.resource::<RequiredObjects>(),
    );
    // Zog jemand aus, kann die Summe kleiner sein als beim letzten Mal.
    let cool_ticks = cool_seen.saturating_sub(last.cool_seen);
    let parts = rate(
        &rules,
        now,
        broken_ticks(
            defects
                .of_unit(unit)
                .filter(|d| required.0.contains_key(&d.type_id)),
            now,
        ),
        cool_ticks / SimTime::TICKS_PER_MINUTE / heads.max(1),
        reaction_ticks(defects.of_unit(unit), &rules, start, now),
    );
    let value_milli = approach(&rules, last.value_milli, parts.target);
    let low_days = if value_milli < rules.notice_below * POINT {
        last.low_days.saturating_add(1)
    } else {
        0
    };
    let entry = TenantSatisfaction {
        value_milli,
        low_days,
        cool_seen,
    };
    world.resource_mut::<Satisfaction>().0.insert(id, entry);
    world
        .resource_mut::<SatisfactionDetails>()
        .0
        .insert(id, parts);
    let status = world.resource::<Contracts>().active[&id].status;
    if low_days >= rules.notice_after_days && status.moves_out_at().is_none() {
        // Auszüge vollzieht der Miettakt, deshalb 08:00.
        let day = now.day() + u64::from(rules.notice_period_days);
        rent::give_notice(world, id, SimTime::at(day, 8, 0), value_milli, now);
    }
    crate::player::tenants::note_rated(world, id, now);
}

/// Bisherige wache Zeit unter der Komfortgrenze, über alle Mitglieder summiert,
/// und ihre Zahl.
fn cool_awake(world: &World, household: HouseholdId) -> (u64, u64) {
    let members = world
        .resource::<Households>()
        .0
        .get(&household)
        .map_or(&[][..], |h| &h.members);
    let agents = &world.resource::<AgentIndex>().0;
    let ticks = members
        .iter()
        .filter_map(|id| world.get::<ClimateExposure>(*agents.get(id)?))
        .map(|exposure| exposure.cool_awake_ticks)
        .sum();
    (ticks, members.len() as u64)
}

/// Zeit der letzten 24 Stunden, in der mindestens einer der `defects` bestand.
fn broken_ticks<'a>(defects: impl Iterator<Item = &'a Defect>, now: SimTime) -> u64 {
    let now = now.ticks();
    let since = now.saturating_sub(SimTime::TICKS_PER_DAY);
    let mut spans: Vec<Range<u64>> = defects
        .map(|d| {
            let end = d.fixed_at.map_or(now, SimTime::ticks);
            d.failed_at.ticks().max(since)..end
        })
        .filter(|span| !span.is_empty())
        .collect();
    spans.sort_unstable_by_key(|span| span.start);
    let (mut sum, mut covered) = (0, since);
    for span in spans {
        sum += span.end.saturating_sub(span.start.max(covered));
        covered = covered.max(span.end);
    }
    sum
}

/// Längste Zeit seit der Meldung eines offenen Mangels oder bis zur Behebung
/// eines, der noch im Gedächtnis ist. Ungemeldete zählen nicht. Was vor dem Vertragsbeginn
/// `start` war, hat der Mieter nicht erlebt (Notiz 0098).
fn reaction_ticks<'a>(
    defects: impl Iterator<Item = &'a Defect>,
    rules: &SatisfactionBalance,
    start: SimTime,
    now: SimTime,
) -> u64 {
    let memory = u64::from(rules.reaction_memory_days) * SimTime::TICKS_PER_DAY;
    defects
        .filter_map(|d| {
            let reported = d.report.as_ref()?.reported_at.max(start).ticks();
            let end = match d.fixed_at {
                None => now.ticks(),
                Some(fixed) if fixed.ticks() + memory > now.ticks() => fixed.ticks(),
                Some(_) => return None,
            };
            Some(end.saturating_sub(reported))
        })
        .max()
        .unwrap_or(0)
}

/// Teilfaktoren und Ziel aus den drei Messwerten, ohne Welt.
fn rate(
    rules: &SatisfactionBalance,
    at: SimTime,
    broken_ticks: u64,
    cool_minutes: u64,
    reaction_ticks: u64,
) -> SatisfactionParts {
    let days = |days: u32| u64::from(days) * SimTime::TICKS_PER_DAY;
    let objects = falling(broken_ticks, 0, SimTime::TICKS_PER_DAY);
    let temperature = falling(
        cool_minutes,
        rules.cool_free_minutes.into(),
        rules.cool_full_minutes.into(),
    );
    let reaction = falling(
        reaction_ticks,
        days(rules.reaction_free_days),
        days(rules.reaction_zero_days),
    );
    let weighted: u64 = [
        (rules.weight_objects, objects),
        (rules.weight_temperature, temperature),
        (rules.weight_reaction, reaction),
    ]
    .into_iter()
    .map(|(weight, part)| u64::from(weight) * u64::from(part))
    .sum();
    SatisfactionParts {
        at,
        objects,
        temperature,
        reaction,
        target: (weighted / rules.weight_sum()) as u32,
        cool_minutes_per_head: cool_minutes.try_into().unwrap_or(u32::MAX),
    }
}

/// [`FULL`] bis `free`, 0 ab `zero`, dazwischen linear.
fn falling(x: u64, free: u64, zero: u64) -> u32 {
    if x <= free {
        FULL
    } else if x >= zero {
        0
    } else {
        // `u128`: Die Grenzen im Content sind nach oben offen.
        (u128::from(FULL) * u128::from(zero - x) / u128::from(zero - free)) as u32
    }
}

/// Ein Tagesschritt von `value` in Richtung `target`.
fn approach(rules: &SatisfactionBalance, value: u32, target: u32) -> u32 {
    if target < value {
        target.max(value.saturating_sub(rules.max_drop_per_day.saturating_mul(POINT)))
    } else {
        target.min(value.saturating_add(rules.max_rise_per_day.saturating_mul(POINT)))
    }
}

#[cfg(test)]
mod tests;
