//! Gewichtete Wahl unter den Alternativen eines `WeightedOf`-Schritts
//! (Issue #79). Gezogen wird nur in `execution::descend`; der Index steht
//! danach im Rahmen des Tasks und damit im Hash und im Speicherstand.

use crate::ai::Personality;
use crate::components::Agent;
use crate::determinism::{choice_rng, splitmix64};
use crate::economy::AccountId;
use crate::execution::CurrentTask;
use crate::goods::{ActorInWorld, GoodsCatalog, HeldGoods, carry};
use crate::world::WorldSeed;
use bevy_ecs::prelude::*;
use city_content::{ChoiceWeight, DEPOSIT_TAG, Registry};
use rand_chacha::rand_core::Rng;
use std::collections::BTreeMap;

/// Abschnitt `choices` aus `balance.ron`; aus dem Content abgeleitet, nicht im
/// Hash.
#[derive(Resource, Clone, Debug, Default)]
pub struct ChoiceRules(pub BTreeMap<String, Vec<ChoiceWeight>>);

impl ChoiceRules {
    pub fn from_registry(registry: &Registry) -> Self {
        Self(registry.balance.choices.clone())
    }
}

/// Eigener Gang zum Pfandautomaten mit behaltenem Leergut. Kandidat erst ab dem
/// Volumen `balance.items.return_empties_from`.
pub const RETURN_EMPTIES_TASK: &str = "deposit.return_own";

/// Runde des Flaschensammlers. Kandidat nur mit Platz für ein weiteres Stück.
pub const COLLECT_ROUND_TASK: &str = "deposit.collect_round";

/// Der Flaschensammler löst sein Leergut ein. Kandidat ab
/// `balance.items.collector_return_from`, gegen Ende der Schicht ab dem ersten
/// Stück.
pub const RETURN_ALL_TASK: &str = "deposit.return_all";

/// Gewicht in Tausendsteln.
fn weight(row: &ChoiceWeight, personality: &Personality, empties_volume: u32) -> u64 {
    if row
        .max_empties_volume
        .is_some_and(|max| empties_volume > max)
    {
        return 0;
    }
    let weight = row.base
        + row.thrift * personality.thrift
        + row.conscientiousness * personality.conscientiousness;
    (weight.max(0.0) * 1000.0).round() as u64
}

/// Alternative zum Zug `draw` (gleichverteilt über alle `u64`) aus Paaren
/// (Index, Gewicht). Sind alle Gewichte 0, die letzte.
fn pick(weights: &[(usize, u64)], draw: u64) -> Option<usize> {
    let total: u64 = weights.iter().map(|(_, w)| w).sum();
    let mut rest = ((u128::from(draw) * u128::from(total)) >> 64) as u64;
    for &(index, weight) in weights {
        if rest < weight {
            return Some(index);
        }
        rest -= weight;
    }
    weights.last().map(|(index, _)| *index)
}

/// Volumen des eigenen Leerguts unter dem Getragenen `held`. Was in keine
/// Tasche passt, sprengt jede Grenze.
pub(crate) fn empties_volume(
    catalog: &GoodsCatalog,
    held: &[HeldGoods],
    household: Option<&AccountId>,
) -> u32 {
    held.iter()
        .filter(|h| h.is_own(household) && catalog.has_tag(&h.good, DEPOSIT_TAG))
        .map(|h| {
            let volume = catalog.size(&h.good).and_then(carry::bag_volume);
            volume.map_or(u32::MAX, |v| v.saturating_mul(h.qty))
        })
        .fold(0, u32::saturating_add)
}

/// Wählt unter den ausführbaren Alternativen `startable` (Indizes) nach der
/// Regel `rule`. `None` nur, wenn keine ausführbar ist.
pub(crate) fn choose(
    world: &World,
    entity: Entity,
    task: &CurrentTask,
    rule: &str,
    startable: &[usize],
) -> Option<usize> {
    let agent = world.get::<Agent>(entity)?.id;
    let personality = world
        .get::<Personality>(entity)
        .copied()
        .unwrap_or_default();
    let rows = world.resource::<ChoiceRules>().0.get(rule);
    let limited = rows.is_some_and(|r| r.iter().any(|w| w.max_empties_volume.is_some()));
    let empties = if limited {
        ActorInWorld::of(world, entity, &[]).map_or(0, |actor| {
            let actor = actor.view();
            empties_volume(world.resource(), actor.held, actor.household)
        })
    } else {
        0
    };
    let weights: Vec<(usize, u64)> = startable
        .iter()
        .map(|&i| {
            let row = rows.and_then(|r| r.get(i));
            (i, row.map_or(0, |r| weight(r, &personality, empties)))
        })
        .collect();
    // Der Schritt im Task: die Indizes aller Rahmen vom obersten an.
    let step = task.frames.iter().fold(0, |key, frame| {
        splitmix64(key ^ (u64::from(frame.index) + 1))
    });
    let seed = world.resource::<WorldSeed>().0;
    let draw = choice_rng(seed, task.started_at, step, agent).next_u64();
    pick(&weights, draw)
}

#[cfg(test)]
mod tests;
