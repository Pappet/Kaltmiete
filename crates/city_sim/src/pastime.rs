//! Freizeit der Untätigen (Issue #246, Notiz 0067): Wer nichts Lohnendes findet, bleibt nicht
//! stehen, wo er zuletzt war. Er geht nach Hause, spaziert durch die Außenbereiche oder steht
//! im Kiosk.
//!
//! Es sind nur Wege (`pastime.*` in `tasks.ron`), gestartet beim Namen wie `shop.leave`. Am
//! Ziel ist er wieder untätig und entscheidet wie immer: Jedes Bedürfnis, jede Schicht, jeder
//! Auftrag und jeder Einkauf geht vor, ohne dass hier etwas davon wissen muss.
//!
//! Kein eigener Zustand: Welche Beschäftigung dran ist, folgt aus Seed, ID und Zeit
//! ([`pastime_rng`]). Wer untätig ist, ändert sich dadurch nicht, nur wo er es ist.

use crate::ai::{Location, PlaceIndex, customer_admits};
use crate::components::Agent;
use crate::day_plan::BlockKind;
use crate::determinism::pastime_rng;
use crate::execution::{CurrentTask, TaskChoice};
use crate::objects::ActiveInteraction;
use crate::scheduler::AgentIndex;
use crate::tasks::Binding;
use crate::world::{Clock, WorldSeed};
use crate::{KnownPlaces, Personality, StatusEffects};
use bevy_ecs::prelude::*;
use city_content::{
    AccessContext, OutdoorZoneKind, PASTIME_GOAL, PASTIME_HOME_TASK, PASTIME_SHOP_TASK,
    PASTIME_WALK_TASK, PastimeBalance, PlaceCategory, Registry,
};
use city_core::{AgentId, PlaceId, SimTime};
use rand_chacha::rand_core::Rng;
use std::collections::BTreeMap;

/// Abschnitt `pastime` aus `balance.ron`. Konfiguration, nicht im Hash.
#[derive(Resource, Clone, Debug, Default)]
pub struct PastimeRules(pub PastimeBalance);

impl PastimeRules {
    pub fn from_registry(registry: &Registry) -> Self {
        Self(registry.balance.pastime.clone())
    }
}

/// So lange muss am Ziel Zeit bleiben, bevor er zur Schicht aufbricht. Sonst ginge, wer früh
/// im Betrieb ist, noch einmal heim und gleich wieder hin.
const MIN_STAY_TICKS: u64 = 30 * SimTime::TICKS_PER_MINUTE;

/// Was ein Untätiger in einem Abschnitt tut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pastime {
    Home,
    Walk,
    Shop,
}

/// Der Untätige, für den gewählt wird.
#[derive(Clone, Copy)]
pub(crate) struct Idler<'a> {
    pub id: AgentId,
    pub entity: Entity,
    pub access: &'a AccessContext,
    pub block: Option<BlockKind>,
    /// Kommender Aufbruch zur Schicht, von hier aus.
    pub departure: Option<SimTime>,
    /// Er zieht heute aus und bleibt zu Hause (Notiz 0080).
    pub moving: bool,
}

/// Abschnitt zur Zeit `now` und sein Ende. Der Beginn ist je Bewohner versetzt, damit nicht
/// alle zugleich wechseln.
fn slot_at(rules: &PastimeBalance, seed: u64, id: AgentId, now: SimTime) -> (u64, SimTime) {
    let length = u64::from(rules.slot_minutes.max(1)) * SimTime::TICKS_PER_MINUTE;
    let offset = pastime_rng(seed, u64::MAX, id).next_u64() % length;
    let slot = (now.ticks() + offset) / length;
    (slot, SimTime::from_ticks((slot + 1) * length - offset))
}

/// Ende der laufenden Etappe eines Spaziergangs, vom Ende `end` des Abschnitts zurückgezählt.
fn stage_end(rules: &PastimeBalance, now: SimTime, end: SimTime) -> SimTime {
    let length = u64::from(rules.walk_stage_minutes.max(1)) * SimTime::TICKS_PER_MINUTE;
    SimTime::from_ticks(end.ticks() - (end.ticks() - now.ticks() - 1) / length * length)
}

/// Der Zug für Abschnitt `slot`, ohne Blick auf den davor.
fn draw(
    rules: &PastimeBalance,
    seed: u64,
    id: AgentId,
    personality: &Personality,
    slot: u64,
) -> Pastime {
    // In Tausendsteln, damit die Summe ganzzahlig ist.
    let weigh = |weight: u32, trait_value: f32| {
        (f64::from(weight) * (1000.0 + 500.0 * f64::from(trait_value))).round() as u64
    };
    let weights = [
        (Pastime::Home, weigh(rules.weight_home, 0.0)),
        (
            Pastime::Walk,
            weigh(rules.weight_walk, personality.activity),
        ),
        (
            Pastime::Shop,
            weigh(rules.weight_shop, personality.sociability),
        ),
    ];
    let total: u64 = weights.iter().map(|(_, w)| w).sum();
    let mut rest = pastime_rng(seed, slot, id).next_u64() % total.max(1);
    for (pastime, weight) in weights {
        if rest < weight {
            return pastime;
        }
        rest -= weight;
    }
    Pastime::Home
}

/// Beschäftigung in Abschnitt `slot`. Zweimal hintereinander gibt es nur zu Hause: Wer
/// spazieren war oder im Laden stand, geht danach heim, außer er zieht das jeweils andere.
fn pastime_in(
    rules: &PastimeBalance,
    seed: u64,
    id: AgentId,
    personality: &Personality,
    slot: u64,
) -> Pastime {
    let now = draw(rules, seed, id, personality, slot);
    let before = slot
        .checked_sub(1)
        .map(|s| draw(rules, seed, id, personality, s));
    if before == Some(now) {
        Pastime::Home
    } else {
        now
    }
}

fn enabled(rules: &PastimeBalance) -> bool {
    rules.weight_home + rules.weight_walk + rules.weight_shop > 0
}

/// Was `who` jetzt täte; `None`, wenn er bleibt, wo er ist: ohne Plan, in der Schicht oder
/// ohne Regeln. Außerhalb der Freizeit, also nachts, morgens und zum Abendessen, mit einem
/// Status-Effekt (Erkältung, Erschöpfung) und am Tag des Auszugs bleibt nur zu Hause.
fn current(world: &World, who: Idler) -> Option<(Pastime, SimTime)> {
    let rules = &world.resource::<PastimeRules>().0;
    if !enabled(rules) {
        return None;
    }
    let now = world.resource::<Clock>().now;
    let seed = world.resource::<WorldSeed>().0;
    let (slot, end) = slot_at(rules, seed, who.id, now);
    let pastime = match who.block? {
        BlockKind::Work => return None,
        _ if who.moving => Pastime::Home,
        BlockKind::Leisure => {
            let ill = world
                .get::<StatusEffects>(who.entity)
                .is_some_and(|effects| !effects.active.is_empty());
            let personality = world.get::<Personality>(who.entity);
            let personality = personality.copied().unwrap_or_default();
            if ill {
                Pastime::Home
            } else {
                pastime_in(rules, seed, who.id, &personality, slot)
            }
        }
        BlockKind::Sleep
        | BlockKind::MorningRoutine
        | BlockKind::Dinner
        | BlockKind::Night
        | BlockKind::Sick => Pastime::Home,
    };
    Some((pastime, end))
}

/// Spätestens dann sieht ein Untätiger wieder nach: im Laden am Ende seines Abschnitts, beim
/// Spaziergang am Ende der Etappe. `None` zu Hause, dort gilt die gewöhnliche Untätigkeit.
pub(crate) fn recheck_ticks(world: &World, who: Idler) -> Option<u64> {
    let (pastime, end) = current(world, who)?;
    let now = world.resource::<Clock>().now;
    let rules = &world.resource::<PastimeRules>().0;
    let until = match pastime {
        Pastime::Home => return None,
        Pastime::Shop => end,
        Pastime::Walk => stage_end(rules, now, end),
    };
    Some(until.ticks() - now.ticks())
}

/// Der Weg, den ein Untätiger jetzt geht; `None`, wenn er bleibt. Ist der Laden zu oder
/// voll oder draußen kein Platz, geht er heim.
pub(crate) fn outing(world: &World, who: Idler) -> Option<TaskChoice> {
    let (pastime, end) = current(world, who)?;
    let here = world.get::<Location>(who.entity)?.place;
    match pastime {
        Pastime::Home => go_home(world, who, here),
        Pastime::Shop => go_shop(world, who, here),
        Pastime::Walk => go_walk(world, who, here, end),
    }
}

/// Weg von `here` nach `to`, wenn er dort auch bleiben darf, als Kundschaft auch im eigenen
/// Betrieb. Hin und zurück mit [`MIN_STAY_TICKS`] dazwischen muss vor dem Aufbruch zur
/// Schicht zu schaffen sein.
fn reachable(world: &World, who: Idler, here: PlaceId, to: PlaceId) -> Option<u64> {
    let now = world.resource::<Clock>().now;
    let places = world.resource::<PlaceIndex>();
    let route = places.route_ticks_on_arrival(here, to, now, who.access)?;
    let stays = customer_admits(places, who.access, to, now + route, Some(here));
    let needed = 2 * route + MIN_STAY_TICKS;
    let in_time = who.departure.is_none_or(|leave| now + needed <= leave);
    (in_time && stays).then_some(route)
}

fn choice(task: &str, goal: PlaceId) -> TaskChoice {
    TaskChoice {
        task_id: task.to_owned(),
        bindings: BTreeMap::from([(PASTIME_GOAL.to_owned(), Binding::Place(goal))]),
        first_target: None,
    }
}

/// Der nächste erreichbare Ort mit Raumtyp `kind` im Viertel.
fn nearest(world: &World, who: Idler, here: PlaceId, kind: &str) -> Option<PlaceId> {
    let places = world.resource::<PlaceIndex>();
    let kinds = [kind.to_owned()];
    (places.places_of_kind(here, &kinds).into_iter())
        .filter_map(|p| Some((reachable(world, who, here, p)?, p)))
        .min()
        .map(|(_, p)| p)
}

fn go_home(world: &World, who: Idler, here: PlaceId) -> Option<TaskChoice> {
    let places = world.resource::<PlaceIndex>();
    let goal = match world.get::<KnownPlaces>(who.entity).and_then(|k| k.home) {
        Some(home) => {
            if places.places_in_unit(home).contains(&here) {
                return None;
            }
            reachable(world, who, here, home).map(|_| home)?
        }
        // Ohne Wohnung: in den Saal. Wer in der Notunterkunft ist, bleibt dort.
        None => {
            let kind = &world.resource::<PastimeRules>().0.homeless_kind;
            let hall = nearest(world, who, here, kind)?;
            if places.places_in_unit(hall).contains(&here) {
                return None;
            }
            hall
        }
    };
    Some(choice(PASTIME_HOME_TASK, goal))
}

fn go_shop(world: &World, who: Idler, here: PlaceId) -> Option<TaskChoice> {
    let rules = &world.resource::<PastimeRules>().0;
    let idle = idlers(world, who.id);
    let room = |p: &PlaceId| idle.get(p).copied().unwrap_or(0) < rules.max_per_shop;
    match nearest(world, who, here, &rules.shop_kind).filter(room) {
        Some(shop) if shop == here => None,
        Some(shop) => Some(choice(PASTIME_SHOP_TASK, shop)),
        None => go_home(world, who, here),
    }
}

/// Je Etappe ein zufälliger Gehweg oder Hof; auf der Fahrbahn steht niemand. Dort bleibt er
/// bis zum Ende der Etappe untätig stehen, dann geht es weiter. Das Ziel folgt aus der Etappe:
/// Wer schon dort ist, geht nirgends hin.
fn go_walk(world: &World, who: Idler, here: PlaceId, end: SimTime) -> Option<TaskChoice> {
    let rules = &world.resource::<PastimeRules>().0;
    let places = world.resource::<PlaceIndex>();
    let idle = idlers(world, who.id);
    let mut zones: Vec<PlaceId> = places
        .district_places(here)
        .filter(|m| match m.category {
            PlaceCategory::Outdoor(kind) => kind != OutdoorZoneKind::Street,
            _ => false,
        })
        .map(|m| m.id)
        .collect();
    let stage = stage_end(rules, world.resource::<Clock>().now, end);
    let mut rng = pastime_rng(world.resource::<WorldSeed>().0, stage.ticks(), who.id);
    while !zones.is_empty() {
        let next = zones.swap_remove((rng.next_u64() % zones.len() as u64) as usize);
        if idle.get(&next).copied().unwrap_or(0) >= rules.max_per_zone {
            continue;
        }
        if next == here {
            return None;
        }
        if reachable(world, who, here, next).is_some() {
            return Some(choice(PASTIME_WALK_TASK, next));
        }
    }
    go_home(world, who, here)
}

/// Untätige je Ort außer `me`. Wer in Freizeit unterwegs ist, zählt schon am Ziel.
fn idlers(world: &World, me: AgentId) -> BTreeMap<PlaceId, u32> {
    let mut out = BTreeMap::new();
    for (&id, &entity) in &world.resource::<AgentIndex>().0 {
        if id == me
            || world.get::<Agent>(entity).is_none()
            || world.get::<ActiveInteraction>(entity).is_some()
            || crate::player::by_hand(world, entity)
        {
            continue;
        }
        let place = match world.get::<CurrentTask>(entity) {
            None => world.get::<Location>(entity).map(|l| l.place),
            Some(task) => goal_of(task),
        };
        if let Some(place) = place {
            *out.entry(place).or_default() += 1;
        }
    }
    out
}

/// Wohin ein Gang in der Freizeit führt; `None` bei jedem anderen Task.
fn goal_of(task: &CurrentTask) -> Option<PlaceId> {
    [PASTIME_HOME_TASK, PASTIME_SHOP_TASK, PASTIME_WALK_TASK]
        .contains(&&*task.task_id)
        .then_some(task.place)
}

#[cfg(test)]
mod tests;
