//! Status-Effekte der Bewohner (Issue #57; Projektplan „Status-Effekte“):
//! Zustand, Beginn, Ende und Wirkung.
//!
//! - **Zustand** je Agent: laufende Effekte und Auslösezähler
//!   ([`StatusEffects`]), krankgemeldete Spieltage ([`SickLeave`]). Beide
//!   gehen in den Hash; eine fehlende Komponente zählt wie eine leere.
//! - **Regeln** aus `content/status_effects.ron` ([`StatusCatalog`]).
//! - Ein Effekt beginnt nur über [`set_status`] und endet nur über
//!   [`end_status`]. Beide passen die Abbauraten sofort an
//!   ([`refresh_modifiers`]), auch außerhalb des 5-Minuten-Takts.
//! - Der Takt [`status_tick`] zählt Auslöser und schreibt laufende Effekte
//!   fort.
//! - Ab der Intensität `sick_leave_from` meldet sich ein Bewohner vor der
//!   Schicht krank (Modul `sick`): Die Schicht fällt aus, sein Betrieb rechnet ohne
//!   ihn, und je nach Rolle fehlt der Lohn dafür.
//! - [`StatusEvents`] ist die Zeitleiste für Tests und Report und
//!   geht nicht in den Hash.

use crate::components::Agent;
use crate::determinism::StateHasher;
use crate::needs::{ModifierSource, RateModifier, set_rate_modifier};
use crate::scheduler::{AgentIndex, AgentRng};
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::{Interaction, Registry, StatusEffectDef, StatusEnd, StatusTrigger};
use city_core::rules::Effect;
use city_core::{AgentId, Money, ObjectId, PlaceId, SimTime};
use rand_chacha::rand_core::Rng;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

mod sick;
mod tick;

pub(crate) use sick::{on_sick_leave, wage_after_sick_leave};
pub(crate) use tick::status_tick;

/// Definitionen der Status-Effekte nach ID, aus der `Registry`. Nicht im
/// Speicherstand.
#[derive(Resource, Clone, Debug, Default)]
pub struct StatusCatalog(pub BTreeMap<String, StatusEffectDef>);

impl StatusCatalog {
    pub fn from_registry(registry: &Registry) -> Self {
        Self(registry.status_effects.clone())
    }
}

/// Status-Effekte eines Agenten, nach Effekt-ID sortiert. Gehört zum Zustand;
/// die Komponente gibt es nur, solange etwas darin steht.
#[derive(Component, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StatusEffects {
    /// Laufende Effekte.
    pub active: BTreeMap<String, ActiveStatus>,
    /// Auslösezähler. Nur Einträge, die zählen oder deren Bedingung bei der
    /// letzten Stichprobe galt, damit gleiche Zustände gleich hashen.
    pub progress: BTreeMap<String, TriggerProgress>,
}

/// Laufender Status-Effekt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActiveStatus {
    /// Intensität, 0–1.
    pub intensity: f32,
    /// Restdauer in Ticks: verbleibende Zeit (`StatusEnd::Duration`) bzw.
    /// fehlender Schlaf (`StatusEnd::Sleep`).
    pub remaining: u64,
    pub since: SimTime,
    pub source: StatusSource,
    /// Eine Krankmeldung läuft; sie gilt bis zum Ende des Effekts.
    pub sick_note: bool,
    /// Schlief der Agent bei der letzten Stichprobe? Ein Abschnitt zählt als
    /// Schlaf nur, wenn der Agent an beiden Enden schläft.
    pub asleep: bool,
}

/// Woher ein Status-Effekt kommt. Varianten nur anhängen, nie umbenennen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StatusSource {
    /// Kälte in diesem Raum.
    Cold(PlaceId),
    /// Anhaltend niedriges Bedürfnis.
    LowNeed,
    /// Effekt `SetStatus` einer Interaktion an diesem Objekt.
    Interaction(ObjectId),
    /// Gesetzt durch einen Test.
    Test,
    /// Startwert des Spielers im Szenario (Notiz 0060).
    Start,
    /// Zu viel Alkohol (Notiz 0107).
    Alcohol,
}

impl StatusSource {
    fn hash_into(self, h: &mut StateHasher) {
        let (tag, id) = match self {
            StatusSource::Cold(place) => (1, u64::from(place.raw())),
            StatusSource::LowNeed => (2, 0),
            StatusSource::Interaction(object) => (3, u64::from(object.raw())),
            StatusSource::Test => (4, 0),
            StatusSource::Start => (5, 0),
            StatusSource::Alcohol => (6, 0),
        };
        h.write_u64(tag);
        h.write_u64(id);
    }
}

/// Stand eines Auslösezählers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerProgress {
    /// Gezählte Zeit; bei `StatusTrigger::Alcohol` die, bis alles abgebaut ist.
    pub ticks: u64,
    /// Galt die Bedingung bei der letzten Stichprobe? Ein Abschnitt zählt nur,
    /// wenn sie an beiden Enden gilt. Bei `StatusTrigger::Alcohol`: War es zu viel?
    pub sampled: bool,
}

/// Spieltage, an denen der Agent seine Schicht wegen Krankmeldung auslässt.
/// Gehört zum Zustand; die Komponente entsteht mit der ersten Krankmeldung und
/// behält die letzten 14 Tage; der Wochenlohn blickt sieben zurück.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SickLeave {
    pub days: BTreeSet<u64>,
}

/// Ereignis der Status-Effekte.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusEvent {
    pub at: SimTime,
    pub agent: AgentId,
    pub kind: StatusEventKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StatusEventKind {
    Started {
        status: String,
        intensity: f32,
        source: StatusSource,
    },
    Ended {
        status: String,
        since: SimTime,
    },
    /// Die Schicht am Spieltag `day` fällt aus.
    SickNote {
        day: u64,
        intensity: f32,
    },
    /// Nicht gezahlter Lohn für `days` krankgemeldete Schichten in der Woche
    /// `week`.
    WageLost {
        week: u64,
        days: u32,
        amount: Money,
    },
}

/// Höchstens so viele Ereignisse im Puffer; ältere fallen heraus.
pub const STATUS_EVENTS_CAP: usize = 4096;

/// Zeitleiste der Status-Effekte nach dem Muster von `MaintenanceEvents`.
/// Nicht im Hash und nicht im Speicherstand: Die Simulation schreibt nur hinein.
/// Wovon der Verlauf abhängt, steht in [`StatusEffects`] und [`SickLeave`].
#[derive(Resource, Clone, Debug, Default)]
pub struct StatusEvents(pub VecDeque<StatusEvent>);

impl StatusEvents {
    pub(crate) fn push(&mut self, at: SimTime, agent: AgentId, kind: StatusEventKind) {
        if self.0.len() >= STATUS_EVENTS_CAP {
            self.0.pop_front();
        }
        self.0.push_back(StatusEvent { at, agent, kind });
    }
}

/// Spielstunden aus dem Content in ganzen Ticks.
fn hours_to_ticks(hours: f32) -> u64 {
    (f64::from(hours) * SimTime::TICKS_PER_HOUR as f64).round() as u64
}

/// Beginnt den Effekt `id` bei `entity`. Einziger Weg zu einem laufenden
/// Effekt.
///
/// Die Restdauer folgt aus der Endbedingung; bei `Duration` wird sie
/// gleichverteilt in ganzen Ticks aus dem Zufall des Agenten gezogen, nur
/// dann. Der Auslösezähler des Effekts beginnt von vorn. Läuft der Effekt
/// schon, gilt die höhere Intensität; Restdauer, Beginn und Quelle bleiben.
///
/// `false` ohne Änderung, wenn es den Agenten oder den Effekt nicht gibt.
pub fn set_status(
    world: &mut World,
    entity: Entity,
    id: &str,
    intensity: f32,
    source: StatusSource,
) -> bool {
    let Some(agent) = world.get::<Agent>(entity).map(|a| a.id) else {
        return false;
    };
    let Some(def) = world.resource::<StatusCatalog>().0.get(id) else {
        return false;
    };
    let intensity = intensity.clamp(def.intensity.min, 1.0);
    let end = def.end.clone();
    let mut effects = world
        .get::<StatusEffects>(entity)
        .cloned()
        .unwrap_or_default();
    if let Some(active) = effects.active.get_mut(id) {
        active.intensity = active.intensity.max(intensity);
        world.entity_mut(entity).insert(effects);
        refresh_modifiers(world, entity);
        return true;
    }
    let remaining = match end {
        StatusEnd::Duration {
            min_hours,
            max_hours,
            ..
        } => {
            let (min, max) = (hours_to_ticks(min_hours), hours_to_ticks(max_hours));
            let Some(mut rng) = world.get_mut::<AgentRng>(entity) else {
                return false;
            };
            min + rng.0.next_u64() % (max.saturating_sub(min) + 1)
        }
        StatusEnd::Sleep { hours } => hours_to_ticks(hours),
    };
    let now = world.resource::<Clock>().now;
    effects.progress.remove(id);
    effects.active.insert(
        id.to_owned(),
        ActiveStatus {
            intensity,
            remaining,
            since: now,
            source,
            sick_note: false,
            asleep: crate::climate::is_asleep(world, entity),
        },
    );
    world.entity_mut(entity).insert(effects);
    refresh_modifiers(world, entity);
    world.resource_mut::<StatusEvents>().push(
        now,
        agent,
        StatusEventKind::Started {
            status: id.to_owned(),
            intensity,
            source,
        },
    );
    true
}

/// Beendet den Effekt `id` bei `entity`. Einziger Weg aus einem laufenden
/// Effekt. `false`, wenn er nicht läuft.
pub fn end_status(world: &mut World, entity: Entity, id: &str) -> bool {
    let Some(agent) = world.get::<Agent>(entity).map(|a| a.id) else {
        return false;
    };
    let Some(mut effects) = world.get_mut::<StatusEffects>(entity) else {
        return false;
    };
    let Some(ended) = effects.active.remove(id) else {
        return false;
    };
    if effects.active.is_empty() && effects.progress.is_empty() {
        world.entity_mut(entity).remove::<StatusEffects>();
    }
    refresh_modifiers(world, entity);
    let now = world.resource::<Clock>().now;
    world.resource_mut::<StatusEvents>().push(
        now,
        agent,
        StatusEventKind::Ended {
            status: id.to_owned(),
            since: ended.since,
        },
    );
    true
}

/// Setzt die Abbauraten-Modifikatoren aus den laufenden Effekten von `entity`:
/// je Bedürfnis das Produkt der Faktoren (`need_decay`). Aufgerufen bei jedem
/// Beginn und Ende, dazu nach dem Laden eines Speicherstands, falls der Content
/// inzwischen andere Faktoren nennt. [`set_rate_modifier`] schreibt die Bedürfnisse vorher mit
/// den alten Raten bis zum Wechseltick fort.
pub(crate) fn refresh_modifiers(world: &mut World, entity: Entity) {
    let factors = factors(world, entity, |def| &def.need_decay);
    let modifier = factors
        .into_iter()
        .map(|(need, factor)| (need, RateModifier::factor(factor)))
        .collect();
    set_rate_modifier(world, entity, ModifierSource::StatusEffects, modifier);
}

/// Faktoren auf den Bedürfnisanteil der Bewertung je Interaktions-Tag
/// (`utility_by_tag`) aus den laufenden Effekten von `entity`. Leer ohne
/// Effekt.
pub(crate) fn utility_factors(world: &World, entity: Entity) -> BTreeMap<String, f32> {
    factors(world, entity, |def| &def.utility_by_tag)
}

/// Produkt der Faktoren `of` über alle laufenden Effekte von `entity`, je
/// Schlüssel. Leer ohne Effekt.
fn factors(
    world: &World,
    entity: Entity,
    of: fn(&StatusEffectDef) -> &BTreeMap<String, f32>,
) -> BTreeMap<String, f32> {
    let mut out = BTreeMap::new();
    let Some(effects) = world.get::<StatusEffects>(entity) else {
        return out;
    };
    let catalog = &world.resource::<StatusCatalog>().0;
    for def in effects.active.keys().filter_map(|id| catalog.get(id)) {
        for (key, factor) in of(def) {
            *out.entry(key.clone()).or_insert(1.0) *= factor;
        }
    }
    out
}

/// Wie gut `entity` gerade arbeitet, in Promille: das Produkt über alle laufenden Effekte.
/// Ohne Effekt 1000.
pub(crate) fn work_permille(world: &World, entity: Entity) -> u16 {
    let ids = active_ids(world, entity);
    let catalog = &world.resource::<StatusCatalog>().0;
    let changes = ids.iter().filter_map(|id| catalog.get(id));
    changes.fold(1_000, |all: u16, def| {
        let factor = ((1.0 + def.work_quality) * 1_000.0).round() as u32;
        (u32::from(all) * factor / 1_000) as u16
    })
}

/// `ticks` Dauer der Interaktion, verlängert um die Faktoren der laufenden Effekte von `entity`
/// (`duration_by_tag`): Verkatert geht die Arbeit langsamer. Ohne Effekt unverändert.
pub(crate) fn stretched(
    world: &World,
    entity: Entity,
    interaction: &Interaction,
    ticks: u64,
) -> u64 {
    let factors = factors(world, entity, |def| &def.duration_by_tag);
    let tags = interaction.tags.iter().filter_map(|tag| factors.get(tag));
    // Mehrere Tags derselben Interaktion zählen einmal.
    let factor = tags.copied().fold(None, |max: Option<f32>, f| {
        Some(max.map_or(f, |max| max.max(f)))
    });
    factor.map_or(ticks, |f| (ticks as f64 * f64::from(f)).round() as u64)
}

/// IDs der laufenden Effekte von `entity`, aufsteigend (`HasStatus`).
pub(crate) fn active_ids(world: &World, entity: Entity) -> Vec<String> {
    world
        .get::<StatusEffects>(entity)
        .map(|s| s.active.keys().cloned().collect())
        .unwrap_or_default()
}

/// Wendet die `SetStatus`-Effekte einer regulär beendeten Interaktion an
/// `object` auf den Akteur an.
pub(crate) fn apply_set_status(
    world: &mut World,
    entity: Entity,
    object: ObjectId,
    interaction: &Interaction,
) {
    for effect in &interaction.effects {
        if let Effect::SetStatus { status, intensity } = effect {
            let source = StatusSource::Interaction(object);
            set_status(world, entity, status, *intensity, source);
        }
    }
}

/// `entity` hat `glasses` Gläser Alkohol getrunken: Die Zeit, bis alles abgebaut ist,
/// wächst im Auslösezähler jedes Effekts mit dem Auslöser `Alcohol`. Ab seiner Schwelle ist er
/// gesetzt (`sampled`) und bricht aus, wenn der Zähler leer ist (`tick`). `true`, wenn er es mit
/// diesen Gläsern wurde.
pub(crate) fn drink_alcohol(world: &mut World, entity: Entity, glasses: u32) -> bool {
    if glasses == 0 {
        return false;
    }
    let triggers: Vec<(String, u64, u64)> = (world.resource::<StatusCatalog>().0.iter())
        .filter_map(|(id, def)| match def.trigger {
            StatusTrigger::Alcohol {
                hours_per_glass,
                from_hours,
            } => Some((
                id.clone(),
                hours_to_ticks(hours_per_glass) * u64::from(glasses),
                hours_to_ticks(from_hours),
            )),
            _ => None,
        })
        .collect();
    if triggers.is_empty() {
        return false;
    }
    let mut crossed = false;
    let mut effects = world
        .get::<StatusEffects>(entity)
        .cloned()
        .unwrap_or_default();
    for (id, more, from) in triggers {
        let progress = effects.progress.entry(id).or_default();
        progress.ticks += more;
        crossed |= !progress.sampled && progress.ticks >= from;
        progress.sampled |= progress.ticks >= from;
    }
    world.entity_mut(entity).insert(effects);
    crossed
}

/// Wäre es nach `glasses` Gläsern in `ticks` zu viel, oder ist es das schon?
pub(crate) fn would_overdo(world: &World, entity: Entity, glasses: u32, ticks: u64) -> bool {
    let progress = world.get::<StatusEffects>(entity).map(|s| &s.progress);
    let catalog = &world.resource::<StatusCatalog>().0;
    catalog.iter().any(|(id, def)| {
        let StatusTrigger::Alcohol {
            hours_per_glass,
            from_hours,
        } = def.trigger
        else {
            return false;
        };
        let old = progress.and_then(|p| p.get(id)).copied();
        let old = old.unwrap_or_default();
        let after =
            old.ticks.saturating_sub(ticks) + hours_to_ticks(hours_per_glass) * u64::from(glasses);
        old.sampled || after >= hours_to_ticks(from_hours)
    })
}

/// Schreibt Status-Effekte und Krankheitstage aller Agenten (nach `AgentId`)
/// in den Hash.
pub(crate) fn hash_status(world: &World, h: &mut StateHasher) {
    let index = &world.resource::<AgentIndex>().0;
    h.write_u64(index.len() as u64);
    for (id, &entity) in index {
        h.write_u64(u64::from(id.raw()));
        match world.get::<StatusEffects>(entity) {
            Some(effects) => effects.hash_into(h),
            None => StatusEffects::default().hash_into(h),
        }
        let days = world.get::<SickLeave>(entity).map(|s| &s.days);
        h.write_u64(days.map_or(0, BTreeSet::len) as u64);
        for &day in days.into_iter().flatten() {
            h.write_u64(day);
        }
    }
}

impl StatusEffects {
    fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.active.len() as u64);
        for (id, a) in &self.active {
            h.write_str(id);
            h.write_f32(a.intensity);
            h.write_u64(a.remaining);
            h.write_u64(a.since.ticks());
            a.source.hash_into(h);
            h.write_u64(u64::from(a.sick_note));
            h.write_u64(u64::from(a.asleep));
        }
        h.write_u64(self.progress.len() as u64);
        for (id, p) in &self.progress {
            h.write_str(id);
            h.write_u64(p.ticks);
            h.write_u64(u64::from(p.sampled));
        }
    }
}

#[cfg(test)]
mod tests;
