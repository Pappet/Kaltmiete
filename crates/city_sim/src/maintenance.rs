//! Instandhaltung (Issue #54, 2.8): Verschleißprofile und Eigentümer der
//! Objekte.
//!
//! Dieser Teil ist aus dem Content abgeleitet und nicht im Hash, wie
//! `GoodsCatalog` und `AccountDirectory`: [`WearCatalog`] rechnet die
//! Verschleißprofile aus `objects.ron` einmal in Tausendstel um,
//! [`OwnerDirectory`] ordnet jedem Ort eines Gebäudes das Konto seines
//! Eigentümers zu. Ein Objekt bekommt nur dann einen eigenen Zufall
//! (`ObjectState::wear_rng`), wenn sein Typ ausfallen kann und sein Ort ein
//! Eigentümerkonto hat (Entwurf 1.1, 3.5; O19: Objekte der Stadt fallen in
//! #54 nicht aus).
//!
//! Zur Laufzeit (Entwurf 3): Verschleiß je Nutzung in
//! `objects::advance_interactions` mit Ausfallwurf der aktiven Objekte,
//! Verschleiß je Tag in [`maintenance_tick`] (gestaffelt 04:00–05:15) mit
//! Ausfallwurf der passiven. Jeder Ausfall läuft über [`register_failure`]
//! und legt einen [`Defect`] an; die Defekte stehen im Hash.
//!
//! Gemeldet wird bei der ersten Aktionswahl eines Agenten, der in der
//! Einheit des Defekts steht und dorthin gehört ([`report_on_pick`],
//! Entwurf 4), oder wenn der Spieler sie selbst abschickt
//! (`Intent::ReportDefect`). Die Meldung trägt die Frist der Eigentümer-Politik
//! ([`OwnerPolicies`], Entwurf 5.1).

use crate::determinism::StateHasher;
use crate::economy::{AccountId, CITY_OWNER};
use crate::household::{BROKEN_FLAG, is_broken};
use crate::objects::{ObjectIndex, ObjectState, SmartObject};
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::{Interaction, Registry, WearProfile};
use city_core::rules::Effect;
use city_core::{AgentId, HouseholdId, ObjectId, PlaceId, SimTime};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::Rng;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Verschleißprofil in Tausendsteln Zustandspunkten (100 Punkte = 100 000),
/// beim Laden einmal umgerechnet. `failure_scale` ist im Content ein `f32`;
/// die Ladeprüfung verlangt bei einer Ausfallschwelle einen ganzzahligen
/// Wert ≥ 1, hier wird nur noch gerundet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WearSpec {
    pub per_use_milli: u32,
    pub per_day_milli: u32,
    pub failure_below_milli: u32,
    pub failure_scale: u32,
}

impl WearSpec {
    /// Rechnet ein Content-Profil um (`(x · 1000).round()`).
    pub fn from_profile(p: &WearProfile) -> Self {
        Self {
            per_use_milli: milli(p.per_use),
            per_day_milli: milli(p.per_day),
            failure_below_milli: u32::from(p.failure_below) * crate::objects::CONDITION_SCALE,
            failure_scale: if p.failure_scale.is_finite() && p.failure_scale > 0.0 {
                p.failure_scale.round() as u32
            } else {
                0
            },
        }
    }

    /// Verschleißt der Typ überhaupt (`per_use > 0 || per_day > 0`)?
    pub fn wears(&self) -> bool {
        self.per_use_milli > 0 || self.per_day_milli > 0
    }

    /// Kann der Typ ausfallen (`wears()` und eine Ausfallschwelle)?
    pub fn can_fail(&self) -> bool {
        self.wears() && self.failure_below_milli > 0
    }

    /// Passiv: nur Tagesverschleiß, Ausfallwurf je Tag (im MVP: Heizung).
    pub fn passive(&self) -> bool {
        self.per_use_milli == 0 && self.per_day_milli > 0
    }
}

/// Bruchteil in Tausendstel, gerundet; negative und nicht endliche Werte
/// (von der Ladeprüfung abgewiesen) werden 0.
fn milli(x: f32) -> u32 {
    if x.is_finite() && x > 0.0 {
        (x * 1000.0).round() as u32
    } else {
        0
    }
}

/// Objekttyp → Verschleißprofil; nur Typen mit [`WearSpec::wears`]. Beim
/// Erzeugen der Welt aus der `Registry` gebaut, nicht im Hash.
#[derive(Resource, Clone, Debug, Default)]
pub struct WearCatalog(pub BTreeMap<String, WearSpec>);

impl WearCatalog {
    pub fn from_registry(registry: &Registry) -> Self {
        Self(
            registry
                .objects
                .values()
                .map(|ty| (ty.id.clone(), WearSpec::from_profile(&ty.wear)))
                .filter(|(_, spec)| spec.wears())
                .collect(),
        )
    }
}

/// Ort → Eigentümerkonto (`AccountId::owner(viertel, building.owner)`), beim
/// Bevölkern vor den Objekten gebaut. Es sind genau die Konten, die
/// `plan_accounts` anlegt: Gebäude der Stadt (ohne Konto) fehlen, ebenso
/// Außenzonen und Außenwelt. Abgeleitet, nicht im Hash; Vorbild
/// `AccountDirectory`.
#[derive(Resource, Clone, Debug, Default)]
pub struct OwnerDirectory {
    pub by_place: BTreeMap<PlaceId, AccountId>,
}

impl OwnerDirectory {
    /// Orte des Viertels `district_id` mit ihrem Eigentümerkonto, nach Ort
    /// sortiert (leer bei unbekanntem Viertel).
    pub(crate) fn plan(registry: &Registry, district_id: &str) -> Vec<(PlaceId, AccountId)> {
        let (Some(def), Some(layout)) = (
            registry.district(district_id),
            registry.district_layout(district_id),
        ) else {
            return Vec::new();
        };
        let owners: BTreeMap<&str, AccountId> = def
            .buildings
            .iter()
            .filter(|b| b.owner != CITY_OWNER)
            .map(|b| (b.id.as_str(), AccountId::owner(district_id, &b.owner)))
            .collect();
        layout
            .place_ids()
            .values()
            .filter_map(|&place| {
                let building = layout.place_meta(place)?.building_id.as_deref()?;
                Some((place, owners.get(building)?.clone()))
            })
            .collect()
    }

    /// Konto des Eigentümers am Ort `place`.
    pub fn owner_of(&self, place: PlaceId) -> Option<&AccountId> {
        self.by_place.get(&place)
    }
}

/// Ausfallwahrscheinlichkeit in ppm (0..=1 000 000), ganzzahlig:
/// `(below − c) / scale` = `(below_milli − c_milli) · 1000 / scale` ppm,
/// gekappt auf 1 000 000. 0, wenn `c_milli >= below_milli` oder das Profil
/// keinen Ausfall kennt.
pub fn failure_ppm(spec: &WearSpec, condition_milli: u32) -> u32 {
    if !spec.can_fail() || spec.failure_scale == 0 || condition_milli >= spec.failure_below_milli {
        return 0;
    }
    let gap = u64::from(spec.failure_below_milli - condition_milli);
    (gap * 1000 / u64::from(spec.failure_scale)).min(1_000_000) as u32
}

/// Würfelt nur unterhalb der Schwelle (sonst wird nichts gezogen, die Folge
/// des Objekt-RNG bleibt unverändert): `next_u64() % 1 000 000 < ppm`.
pub fn failure_roll(rng: &mut ChaCha8Rng, spec: &WearSpec, condition_milli: u32) -> bool {
    let ppm = failure_ppm(spec, condition_milli);
    if ppm == 0 {
        return false;
    }
    rng.next_u64() % 1_000_000 < u64::from(ppm)
}

/// Ausfallwurf am Objekt (Entwurf 3.3): kein Wurf, wenn es schon kaputt ist,
/// über der Schwelle liegt oder keinen eigenen Zufall hat (Typ kann nicht
/// ausfallen, Ort ohne Eigentümerkonto, Testaufbau über `from_type`). Setzt
/// das Flag nicht; das tut der Aufrufer im selben Zugriff.
pub(crate) fn failure_roll_state(state: &mut ObjectState, spec: &WearSpec) -> bool {
    if is_broken(state) {
        return false;
    }
    let condition = state.condition_milli;
    let Some(rng) = state.wear_rng.as_mut() else {
        return false;
    };
    failure_roll(rng, spec, condition)
}

/// Verschleiß je Nutzung (Entwurf 3.1), gesättigt bei 0.
pub(crate) fn wear_on_use(state: &mut ObjectState, spec: &WearSpec) {
    state.condition_milli = state.condition_milli.saturating_sub(spec.per_use_milli);
}

/// Setzt die Interaktion den Zustand (`SetCondition`, alle `repair.*`)? Dann
/// verschleißt sie nicht (Entwurf 3.1).
pub(crate) fn sets_condition(interaction: &Interaction) -> bool {
    interaction
        .effects
        .iter()
        .any(|e| matches!(e, Effect::SetCondition { .. }))
}

/// Zahl der Staffeln des Tagesverschleißes: Objekt `id` verschleißt in der
/// Staffel `id % 16`, also um 04:00 + 5 min · (`id % 16`).
pub const WEAR_SLOTS: usize = 16;
/// Beginn des Tagesverschleißes (Tick des Tages, 04:00).
pub const DAILY_WEAR_START: u64 = 4 * SimTime::TICKS_PER_HOUR;

/// Staffel des Tagesverschleißes für ein Objekt.
pub fn wear_slot(id: ObjectId) -> usize {
    (id.raw() % WEAR_SLOTS as u32) as usize
}

/// Staffel des Tagesverschleißes für den Rastertick `now`, sonst `None`:
/// `[04:00, 04:00 + 16 · 5 min)`, gerechnet in Ticks.
pub fn daily_wear_slot(now: SimTime) -> Option<usize> {
    let tick = now.tick_of_day();
    let end = DAILY_WEAR_START + WEAR_SLOTS as u64 * SimTime::NEEDS_PERIOD;
    if !now.is_aligned(SimTime::NEEDS_PERIOD) || !(DAILY_WEAR_START..end).contains(&tick) {
        return None;
    }
    Some(((tick - DAILY_WEAR_START) / SimTime::NEEDS_PERIOD) as usize)
}

/// Objekte mit Verschleiß je Staffel, je Staffel aufsteigend nach `ObjectId`.
/// Beim Spawnen gefüllt, abgeleitet, nicht im Hash.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct WearSlots(pub [Vec<ObjectId>; WEAR_SLOTS]);

impl WearSlots {
    pub(crate) fn insert(&mut self, id: ObjectId) {
        let slot = &mut self.0[wear_slot(id)];
        if let Err(at) = slot.binary_search(&id) {
            slot.insert(at, id);
        }
    }
}

/// Nummer einer Einheit in [`UnitIndex`].
pub type UnitNr = u32;

/// Einheit eines Objekts: `<viertel>/<einheit>` (wie `RoomClimate`). Kopien
/// des Viertels teilen Einheits-IDs, deshalb mit Viertel.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct UnitKey(pub String);

/// Ort → Einheitennummer, beim Bevölkern aus dem Viertel abgeleitet
/// (Einheiten in Reihenfolge der Viertel und `PlaceId`), nicht im Hash
/// (Entwurf 1.4, Kritik 2 K6). Dazu die Einheiten mit möglichem Melder: die
/// Wohnungen der Haushalte (auch des Spielers) und die Einheiten, in denen jemand Personal
/// ist. Nur deren Defekte kommen in [`Defects::unreported`].
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct UnitIndex {
    pub by_place: BTreeMap<PlaceId, UnitNr>,
    /// Lesbarer Schlüssel je Nummer.
    pub keys: Vec<UnitKey>,
    pub with_reporter: BTreeSet<UnitNr>,
}

impl UnitIndex {
    /// Trägt die Einheiten des Viertels `district_id` ein.
    pub(crate) fn add_district(&mut self, registry: &Registry, district_id: &str) {
        let Some(layout) = registry.district_layout(district_id) else {
            return;
        };
        let mut places: Vec<PlaceId> = layout.place_ids().values().copied().collect();
        places.sort_unstable();
        let mut numbers: BTreeMap<String, UnitNr> = BTreeMap::new();
        for place in places {
            let Some(unit) = layout.place_meta(place).and_then(|m| m.unit_id.as_ref()) else {
                continue;
            };
            let nr = *numbers.entry(unit.clone()).or_insert_with(|| {
                self.keys.push(UnitKey(format!("{district_id}/{unit}")));
                (self.keys.len() - 1) as UnitNr
            });
            self.by_place.insert(place, nr);
        }
    }

    pub fn unit_of(&self, place: PlaceId) -> Option<UnitNr> {
        self.by_place.get(&place).copied()
    }

    pub fn key(&self, nr: UnitNr) -> Option<&UnitKey> {
        self.keys.get(nr as usize)
    }
}

/// Einheiten mit möglichem Melder im Zustand der Welt (Entwurf 1.4, 4.1):
/// Wohnungen von Haushalten mit Mitgliedern und jede Einheit, in der ein
/// Agent mit Rolle Personal ist. Der Spieler zählt mit seiner Stelle nicht: Er hat dort nur
/// in der Schicht Rechte.
pub(crate) fn units_with_reporter(world: &mut World) -> BTreeSet<UnitNr> {
    let index = world.resource::<UnitIndex>();
    let mut units: BTreeSet<UnitNr> = world
        .resource::<crate::population::Households>()
        .0
        .values()
        .filter(|hh| !hh.members.is_empty())
        .filter_map(|hh| index.unit_of(hh.home?))
        .collect();
    let places: Vec<(PlaceId, UnitNr)> = index.by_place.iter().map(|(&p, &n)| (p, n)).collect();
    let mut q = world.query_filtered::<Entity, With<crate::day_plan::Role>>();
    let staff: Vec<Entity> = q.iter(world).collect();
    for entity in staff {
        // Auch wer nur aushilft, ist kein Melder.
        if crate::player::job::has_post(world, entity)
            || crate::business::substitute::stint_of(world, entity).is_some()
        {
            continue;
        }
        for &(place, nr) in &places {
            if !units.contains(&nr) && crate::ai::agent_is_staff_at(world, entity, place) {
                units.insert(nr);
            }
        }
    }
    units
}

/// Baut [`UnitIndex::with_reporter`] und [`Defects::unreported`] neu, wenn sich
/// die möglichen Melder geändert haben: ein Haushalt oder Personal kam oder
/// ging. So gleichen beide immer dem Neubau aus dem Zustand.
pub(crate) fn reporters_changed(world: &mut World) {
    let with_reporter = units_with_reporter(world);
    world.resource_mut::<UnitIndex>().with_reporter = with_reporter;
    let units = world.resource::<UnitIndex>();
    let (_, unreported) = world.resource::<Defects>().rebuilt_indexes(units);
    world.resource_mut::<Defects>().unreported = unreported;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DefectId(pub u32);

/// Wie ein Defekt entstand. Nur anhängen; feste Hash-Kennung.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FailureOrigin {
    /// Ab Start kaputt (Viertel oder Szenario) (0).
    Start,
    /// Ausfallwurf nach einer Nutzung (1).
    Use,
    /// Ausfallwurf im Tagestakt (2).
    Day,
    /// Testhaken `fail_object_for_test` (3).
    Test,
}

impl FailureOrigin {
    const fn hash_tag(self) -> u64 {
        match self {
            FailureOrigin::Start => 0,
            FailureOrigin::Use => 1,
            FailureOrigin::Day => 2,
            FailureOrigin::Test => 3,
        }
    }
}

/// Die Meldung eines Defekts (Issue: „eigenes Datenobjekt mit Objekt,
/// Einheit, Melder und Meldezeitpunkt“). Der Mietvertrag speichert sie nicht;
/// er findet die Mängel seiner Wohnung über [`Defect::unit`]
/// (`rent::open_defects_of`). 2.10 rechnet ab `reported_at`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefectReport {
    pub reported_at: SimTime,
    pub reporter: AgentId,
    /// Haushalt des Melders, wenn er hier wohnt; `None` bei Personal.
    pub household: Option<HouseholdId>,
    /// Frist der Eigentümer-Regel: `reported_at + Reaktionszeit`, auf das
    /// 5-Minuten-Raster aufgerundet; `None` ohne Eigentümer oder bei der
    /// Politik „nie“.
    pub deadline: Option<SimTime>,
}

impl DefectReport {
    fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.reported_at.ticks());
        h.write_u64(u64::from(self.reporter.raw()));
        match self.household {
            Some(hh) => {
                h.write_u64(1);
                h.write_u64(u64::from(hh.raw()));
            }
            None => h.write_u64(0),
        }
        hash_time(h, self.deadline);
    }
}

/// Ein Ausfall (Entwurf 1.4). Ein Objekt hat höchstens einen offenen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Defect {
    pub id: DefectId,
    pub object: ObjectId,
    pub type_id: String,
    pub place: PlaceId,
    /// `None` für Objekte ohne Einheit (Außenwelt, Straße): nie gemeldet.
    pub unit: Option<UnitKey>,
    /// Eigentümerkonto des Gebäudes; `None` ohne Konto (`city`) oder ohne
    /// Gebäude.
    pub owner: Option<AccountId>,
    pub origin: FailureOrigin,
    pub failed_at: SimTime,
    /// Meldung (Commit 4); `None` = ungemeldet.
    pub report: Option<DefectReport>,
    pub fixed_at: Option<SimTime>,
    /// Aktiver Auftrag (`craft::CraftJobs`); bleibt am behobenen Defekt als
    /// Verweis stehen.
    pub job: Option<crate::craft::JobId>,
    /// Neuversuch der Eigentümer-Regel frühestens dann (kein Geld, kein
    /// Betrieb, aufgegeben; Entwurf 5.2, 7.3); auf dem Raster.
    pub retry_at: Option<SimTime>,
}

impl Defect {
    /// Noch nicht gemeldet.
    pub fn is_unreported(&self) -> bool {
        self.report.is_none()
    }

    fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(u64::from(self.id.0));
        h.write_u64(u64::from(self.object.raw()));
        h.write_str(&self.type_id);
        h.write_u64(u64::from(self.place.raw()));
        match &self.unit {
            Some(unit) => {
                h.write_u64(1);
                h.write_str(&unit.0);
            }
            None => h.write_u64(0),
        }
        match &self.owner {
            Some(owner) => {
                h.write_u64(1);
                owner.hash_into(h);
            }
            None => h.write_u64(0),
        }
        h.write_u64(self.origin.hash_tag());
        h.write_u64(self.failed_at.ticks());
        match &self.report {
            Some(report) => {
                h.write_u64(1);
                report.hash_into(h);
            }
            None => h.write_u64(0),
        }
        hash_time(h, self.fixed_at);
        match self.job {
            Some(job) => {
                h.write_u64(1);
                h.write_u64(u64::from(job.0));
            }
            None => h.write_u64(0),
        }
        hash_time(h, self.retry_at);
    }
}

pub(crate) fn hash_time(h: &mut StateHasher, t: Option<SimTime>) {
    match t {
        Some(t) => {
            h.write_u64(1);
            h.write_u64(t.ticks());
        }
        None => h.write_u64(0),
    }
}

fn hash_counts(h: &mut StateHasher, map: &BTreeMap<String, u64>) {
    h.write_u64(map.len() as u64);
    for (k, v) in map {
        h.write_str(k);
        h.write_u64(*v);
    }
}

/// Zähler je Objekttyp (Entwurf 1.4, im Hash). Alle Felder entstehen schon
/// hier, damit spätere Commits den Hash ohne Defekte nicht ändern.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefectCounters {
    /// Je Objekttyp: Ausfälle, Meldungen, Behebungen (mit und ohne Meldung).
    pub failures: BTreeMap<String, u64>,
    pub reports: BTreeMap<String, u64>,
    pub fixes: BTreeMap<String, u64>,
    /// Je Objekttyp: Behebungen gemeldeter Defekte (Nenner des Mittels).
    pub reported_fixes: BTreeMap<String, u64>,
    /// Je Objekttyp: Summe und Maximum der Ticks Meldung → Behebung.
    pub reaction_ticks: BTreeMap<String, u64>,
    pub reaction_max_ticks: BTreeMap<String, u64>,
    /// Aufträge, die die Eigentümer-Regel mangels Geld verschoben hat.
    pub deferred_for_funds: u64,
}

impl DefectCounters {
    fn hash_into(&self, h: &mut StateHasher) {
        hash_counts(h, &self.failures);
        hash_counts(h, &self.reports);
        hash_counts(h, &self.fixes);
        hash_counts(h, &self.reported_fixes);
        hash_counts(h, &self.reaction_ticks);
        hash_counts(h, &self.reaction_max_ticks);
        h.write_u64(self.deferred_for_funds);
    }
}

/// Offene und behobene Defekte (Entwurf 1.4, im Hash bis auf die Indizes).
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Defects {
    /// Offene Defekte (nicht behoben), nach ID.
    pub open: BTreeMap<DefectId, Defect>,
    /// Behobene, `retain_closed_days` lang; danach beim Takt um 04:00
    /// entfernt.
    pub closed: BTreeMap<DefectId, Defect>,
    pub next_id: u32,
    pub counters: DefectCounters,
    /// Abgeleitet, nicht im Hash: offener Defekt je Objekt.
    pub by_object: BTreeMap<ObjectId, DefectId>,
    /// Abgeleitet, nicht im Hash: ungemeldete offene Defekte je Einheit, nur
    /// Einheiten mit möglichem Melder ([`UnitIndex::with_reporter`]).
    pub unreported: BTreeMap<UnitNr, BTreeSet<DefectId>>,
}

impl Defects {
    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(u64::from(self.next_id));
        for map in [&self.open, &self.closed] {
            h.write_u64(map.len() as u64);
            for defect in map.values() {
                defect.hash_into(h);
            }
        }
        self.counters.hash_into(h);
    }

    /// Offener Defekt am Objekt.
    pub fn open_at(&self, object: ObjectId) -> Option<&Defect> {
        self.open.get(self.by_object.get(&object)?)
    }

    /// Alle Defekte der Einheit `unit`: erst offene, dann behobene (soweit
    /// noch aufbewahrt), je nach ID.
    pub fn of_unit<'a>(&'a self, unit: &'a UnitKey) -> impl Iterator<Item = &'a Defect> {
        self.open
            .values()
            .chain(self.closed.values())
            .filter(move |d| d.unit.as_ref() == Some(unit))
    }

    /// Die abgeleiteten Indizes aus dem gehashten Zustand neu gebaut
    /// (Prüfung `indexes_match_rebuild`).
    pub fn rebuilt_indexes(
        &self,
        units: &UnitIndex,
    ) -> (
        BTreeMap<ObjectId, DefectId>,
        BTreeMap<UnitNr, BTreeSet<DefectId>>,
    ) {
        let by_object = self.open.values().map(|d| (d.object, d.id)).collect();
        let mut unreported: BTreeMap<UnitNr, BTreeSet<DefectId>> = BTreeMap::new();
        for d in self.open.values().filter(|d| d.is_unreported()) {
            if let Some(nr) = units.unit_of(d.place)
                && units.with_reporter.contains(&nr)
            {
                unreported.entry(nr).or_default().insert(d.id);
            }
        }
        (by_object, unreported)
    }
}

/// Regeln der Instandhaltung aus `balance.maintenance`, abgeleitet.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct MaintenanceRules {
    /// Behobene Defekte so viele Ticks behalten.
    pub retain_closed_ticks: u64,
    /// Objekttypen, deren Meldung als dringend gilt (Report, Monitor).
    pub urgent: BTreeSet<String>,
}

impl MaintenanceRules {
    pub fn from_registry(registry: &Registry) -> Self {
        Self {
            retain_closed_ticks: u64::from(registry.balance.maintenance.retain_closed_days)
                * SimTime::TICKS_PER_DAY,
            urgent: registry
                .balance
                .maintenance
                .urgent
                .iter()
                .cloned()
                .collect(),
        }
    }
}

/// Ereignis der Instandhaltung (Debug, nicht im Hash; Entwurf 1.11).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaintenanceEvent {
    pub at: SimTime,
    pub kind: MaintenanceEventKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MaintenanceEventKind {
    Failed {
        object: ObjectId,
        defect: DefectId,
        origin: FailureOrigin,
    },
    /// Gemeldet; `urgent` für Typen aus `balance.maintenance.urgent`
    /// (`EventKind::UrgentDefect` wird nicht zugestellt, Entwurf 1.11).
    Reported {
        defect: DefectId,
        reporter: AgentId,
        urgent: bool,
    },
    /// Eigentümer-Regel verschoben (kein Geld, kein Betrieb, aufgegeben).
    Deferred { defect: DefectId, retry_at: SimTime },
    Ordered {
        job: crate::craft::JobId,
        defect: Option<DefectId>,
        quoted_start: SimTime,
        price: city_core::Money,
    },
    Assigned {
        job: crate::craft::JobId,
        agent: AgentId,
    },
    Underway {
        job: crate::craft::JobId,
        agent: AgentId,
    },
    /// Zurück in die Schlange: Abbruch, Ablauf der Zuteilung, Invariante.
    Requeued {
        job: crate::craft::JobId,
        cause: RequeueCause,
    },
    GaveUp {
        job: crate::craft::JobId,
        attempts: u8,
    },
    /// Repariert vom Agenten; `job` bei regulärem Abschluss eines Auftrags.
    Repaired {
        job: Option<crate::craft::JobId>,
        object: ObjectId,
        agent: AgentId,
        condition: u8,
    },
    /// Storniert; `call_out` mit gebuchter Anfahrt, `stale` ohne Kosten, weil
    /// das Objekt anders heil wurde oder der Zahler fehlt.
    Cancelled {
        job: crate::craft::JobId,
        call_out: bool,
        stale: bool,
    },
    /// Buchung der Reparatur (`call_out == false`) oder Anfahrt gescheitert.
    Unpaid {
        job: crate::craft::JobId,
        call_out: bool,
    },
    /// Repariert vom auswärtigen Betrieb (Issue #221), ohne Agenten.
    RepairedFromOutside {
        job: crate::craft::JobId,
        object: ObjectId,
        condition: u8,
    },
}

/// Warum ein Auftrag zurück in die Schlange ging (Entwurf 1.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequeueCause {
    TaskAborted,
    BlockEnded,
    NotCraftsman,
    Timeout,
    Invariant,
}

/// Höchstens so viele Ereignisse im Puffer; ältere fallen heraus.
pub const MAINTENANCE_EVENTS_CAP: usize = 4096;

/// Zeitleiste der Instandhaltung nach dem Muster von `TaskEvents`: für
/// Tests der Kausalkette, Monitor und Report. Nicht im Hash.
#[derive(Resource, Clone, Debug, Default)]
pub struct MaintenanceEvents(pub VecDeque<MaintenanceEvent>);

impl MaintenanceEvents {
    pub(crate) fn push(&mut self, at: SimTime, kind: MaintenanceEventKind) {
        if self.0.len() >= MAINTENANCE_EVENTS_CAP {
            self.0.pop_front();
        }
        self.0.push_back(MaintenanceEvent { at, kind });
    }
}

/// Der einzige Weg zu einem Defekt (Entwurf 3.4): setzt das Flag `broken`,
/// weckt Schlangen am Ort, legt den Defekt an und meldet `Failed`. Ein
/// Objekt mit offenem Defekt bleibt unverändert (`None`), ebenso ein
/// unbekanntes. Außerhalb des Zeitplans ruft der Aufrufer danach
/// `settle_queues`. In der Wohnung des Spielers geht eine Nachricht in sein
/// Postfach.
///
/// Hat das Objekt schon einen Auftrag, übernimmt der Defekt ihn (Verweis in
/// beide Richtungen): Ein Ausfall nach Nutzung setzt in
/// `advance_interactions` erst das Flag, und ein `Order`-Schritt im selben
/// Tick vergibt den Auftrag vor diesem Aufruf.
pub fn register_failure(
    world: &mut World,
    object: ObjectId,
    origin: FailureOrigin,
) -> Option<DefectId> {
    if world.resource::<Defects>().by_object.contains_key(&object) {
        return None;
    }
    let entity = *world.resource::<ObjectIndex>().0.get(&object)?;
    let (type_id, place) = {
        let obj = world.get::<SmartObject>(entity)?;
        (obj.type_id.clone(), obj.place)
    };
    world
        .get_mut::<ObjectState>(entity)?
        .set_flag(BROKEN_FLAG, true);
    crate::queues::touch_object(world, object);
    let now = world.resource::<Clock>().now;
    let units = world.resource::<UnitIndex>();
    let unit_nr = units.unit_of(place);
    let unit = unit_nr.and_then(|nr| units.key(nr)).cloned();
    let reportable = unit_nr.filter(|nr| units.with_reporter.contains(nr));
    let owner = world.resource::<OwnerDirectory>().owner_of(place).cloned();
    let job = world
        .resource::<crate::craft::CraftJobs>()
        .by_object
        .get(&object)
        .copied();
    let mut defects = world.resource_mut::<Defects>();
    let id = DefectId(defects.next_id);
    defects.next_id += 1;
    *defects
        .counters
        .failures
        .entry(type_id.clone())
        .or_default() += 1;
    defects.open.insert(
        id,
        Defect {
            id,
            object,
            type_id,
            place,
            unit,
            owner,
            origin,
            failed_at: now,
            report: None,
            fixed_at: None,
            job,
            retry_at: None,
        },
    );
    defects.by_object.insert(object, id);
    if let Some(nr) = reportable {
        defects.unreported.entry(nr).or_default().insert(id);
    }
    if let Some(job) = job
        && let Some(active) = world
            .resource_mut::<crate::craft::CraftJobs>()
            .active
            .get_mut(&job)
    {
        debug_assert!(active.defect.is_none(), "Auftrag mit fremdem Defekt");
        active.defect = Some(id);
    }
    world.resource_mut::<MaintenanceEvents>().push(
        now,
        MaintenanceEventKind::Failed {
            object,
            defect: id,
            origin,
        },
    );
    crate::player::mailbox::note_failure(world, id, now);
    Some(id)
}

/// Schließt den offenen Defekt am Objekt, das wieder heil ist (Entwurf
/// 6.6, Schritt 3). Ohne offenen Defekt ein No-op. Aufgerufen nur über den
/// Reparaturweg `craft::on_repaired`, der den Auftrag vorher beendet.
pub(crate) fn close_defect(world: &mut World, object: ObjectId, now: SimTime) -> Option<DefectId> {
    let id = *world.resource::<Defects>().by_object.get(&object)?;
    let place = world.resource::<Defects>().open.get(&id)?.place;
    let unit_nr = world.resource::<UnitIndex>().unit_of(place);
    let mut defects = world.resource_mut::<Defects>();
    defects.by_object.remove(&object);
    let mut defect = defects.open.remove(&id)?;
    if let Some(nr) = unit_nr
        && let Some(set) = defects.unreported.get_mut(&nr)
    {
        set.remove(&id);
        if set.is_empty() {
            defects.unreported.remove(&nr);
        }
    }
    defect.fixed_at = Some(now);
    let counters = &mut defects.counters;
    *counters.fixes.entry(defect.type_id.clone()).or_default() += 1;
    if let Some(report) = &defect.report {
        let ticks = now.ticks().saturating_sub(report.reported_at.ticks());
        *counters
            .reported_fixes
            .entry(defect.type_id.clone())
            .or_default() += 1;
        *counters
            .reaction_ticks
            .entry(defect.type_id.clone())
            .or_default() += ticks;
        let max = counters
            .reaction_max_ticks
            .entry(defect.type_id.clone())
            .or_default();
        *max = (*max).max(ticks);
    }
    defects.closed.insert(id, defect);
    Some(id)
}

/// Politik eines Eigentümerkontos (Entwurf 1.6, 5.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OwnerPolicy {
    /// Reaktionszeit ab Meldung in Ticks; `None` = nie (#56
    /// „Vernachlässigter Mangel“).
    pub reaction: Option<u64>,
}

/// Politik je Eigentümerkonto, beim Bevölkern aus `balance.maintenance`
/// aufgelöst (Eigentümer-ID → Politik; Konto je Kopie des Viertels).
/// Abgeleitet, nicht im Hash.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnerPolicies {
    pub by_owner: BTreeMap<AccountId, OwnerPolicy>,
    pub default: OwnerPolicy,
}

impl OwnerPolicies {
    /// Politik des Namens `name` aus `balance.maintenance.policies`; ein
    /// unbekannter Name (die Ladeprüfung weist ihn ab) gilt als „nie“.
    fn policy(registry: &Registry, name: &str) -> OwnerPolicy {
        OwnerPolicy {
            reaction: registry
                .balance
                .maintenance
                .policies
                .get(name)
                .and_then(|p| p.reaction_minutes)
                .map(|m| u64::from(m) * SimTime::TICKS_PER_MINUTE),
        }
    }

    /// Trägt die Eigentümer des Viertels `district_id` ein (ohne `city`);
    /// Szenario-Überschreibungen stehen schon in `balance`.
    pub(crate) fn add_district(&mut self, registry: &Registry, district_id: &str) {
        let maintenance = &registry.balance.maintenance;
        self.default = Self::policy(registry, &maintenance.default_policy);
        let Some(def) = registry.district(district_id) else {
            return;
        };
        for building in def.buildings.iter().filter(|b| b.owner != CITY_OWNER) {
            let name = maintenance
                .owners
                .get(&building.owner)
                .unwrap_or(&maintenance.default_policy);
            self.by_owner.insert(
                AccountId::owner(district_id, &building.owner),
                Self::policy(registry, name),
            );
        }
    }

    /// Politik des Kontos; fehlt es, die Standardpolitik.
    pub fn of(&self, owner: &AccountId) -> OwnerPolicy {
        self.by_owner.get(owner).copied().unwrap_or(self.default)
    }
}

/// Auf das 5-Minuten-Raster aufgerundet (Fristen, Entwurf 4.2, 10.2).
pub fn ceil_to_grid(t: SimTime) -> SimTime {
    SimTime(t.ticks().div_ceil(SimTime::NEEDS_PERIOD) * SimTime::NEEDS_PERIOD)
}

/// Haken der Aktionswahl (Entwurf 4.1): Steht der wählende Agent in einer
/// Einheit mit ungemeldeten Defekten und gehört er dorthin (Mitglied des
/// Haushalts der Wohnung oder Personal am Ort), meldet er alle, in
/// `DefectId`-Reihenfolge. Läuft am Anfang von `apply_pick`, sequentiell in
/// `AgentId`-Reihenfolge: Bemerken zwei im selben Tick, meldet der mit der
/// kleineren ID. Der häufigste Fall ist ein Blick auf eine leere Map.
pub(crate) fn report_on_pick(world: &mut World, agent: AgentId, entity: Entity, now: SimTime) {
    if world.resource::<Defects>().unreported.is_empty() {
        return;
    }
    let Some(at) = world.get::<crate::ai::Location>(entity).map(|l| l.place) else {
        return;
    };
    let Some(unit) = world.resource::<UnitIndex>().unit_of(at) else {
        return;
    };
    let Some(ids) = world.resource::<Defects>().unreported.get(&unit).cloned() else {
        return;
    };
    let Some(household) = belongs_to(world, entity, unit, at) else {
        return;
    };
    for id in ids {
        file_report(world, id, agent, household, now);
    }
}

/// Haushalt des Agenten und die Einheit, in der er wohnt.
pub(crate) fn home_unit(world: &World, entity: Entity) -> Option<(HouseholdId, UnitNr)> {
    let household = world.get::<crate::population::HouseholdMember>(entity)?.0;
    let households = &world.resource::<crate::population::Households>().0;
    let home = households.get(&household)?.home?;
    Some((household, world.resource::<UnitIndex>().unit_of(home)?))
}

/// Gehört der Agent in die Einheit `unit`? `Some(Some(hh))` als Mitglied
/// des Haushalts, der dort wohnt; `Some(None)` als Personal am Ort `at`;
/// sonst `None`.
fn belongs_to(
    world: &World,
    entity: Entity,
    unit: UnitNr,
    at: PlaceId,
) -> Option<Option<HouseholdId>> {
    let resident = home_unit(world, entity)
        .filter(|&(_, home)| home == unit)
        .map(|(household, _)| household);
    if resident.is_some() {
        return Some(resident);
    }
    crate::ai::agent_is_staff_at(world, entity, at).then_some(None)
}

/// Die Meldung (Entwurf 4.2): Frist aus der Politik des Eigentümers, auf das
/// Raster aufgerundet; der Defekt verlässt den Index der ungemeldeten. Ein
/// gemeldeter bleibt, wie er ist.
pub(crate) fn file_report(
    world: &mut World,
    id: DefectId,
    reporter: AgentId,
    household: Option<HouseholdId>,
    now: SimTime,
) {
    let Some(defect) = world.resource::<Defects>().open.get(&id) else {
        return;
    };
    if defect.report.is_some() {
        return;
    }
    let type_id = defect.type_id.clone();
    let deadline = defect
        .owner
        .as_ref()
        .and_then(|o| world.resource::<OwnerPolicies>().of(o).reaction)
        .map(|reaction| ceil_to_grid(now + reaction));
    debug_assert!(deadline.is_none_or(|t| t.is_aligned(SimTime::NEEDS_PERIOD)));
    let unit = world.resource::<UnitIndex>().unit_of(defect.place);
    let urgent = world
        .resource::<MaintenanceRules>()
        .urgent
        .contains(&type_id);
    let mut defects = world.resource_mut::<Defects>();
    if let Some(d) = defects.open.get_mut(&id) {
        d.report = Some(DefectReport {
            reported_at: now,
            reporter,
            household,
            deadline,
        });
    }
    if let Some(nr) = unit
        && let Some(set) = defects.unreported.get_mut(&nr)
    {
        set.remove(&id);
        if set.is_empty() {
            defects.unreported.remove(&nr);
        }
    }
    *defects.counters.reports.entry(type_id).or_default() += 1;
    world.resource_mut::<MaintenanceEvents>().push(
        now,
        MaintenanceEventKind::Reported {
            defect: id,
            reporter,
            urgent,
        },
    );
    crate::player::mailbox::note_house_defect(world, id, now);
}

/// Periodischer Takt der Instandhaltung (Entwurf 3.2), nach
/// `household_tick` und vor `update_climate`.
///
/// **Rasterwache:** Der Satz `Periodic` läuft im vollen Lauf in jedem Tick;
/// nur auf dem 5-Minuten-Raster tut dieses System etwas. Das Raster ist
/// immer ein periodischer Takt (`scheduler::PERIODIC_TICKS`), der
/// Ereignissprung besucht also genau dieselben Ticks; einen eigenen Term in
/// `next_event_tick` braucht es nicht (Entwurf 10.2).
///
/// 1. Tagesverschleiß in der Staffel des Ticks (04:00–05:15), danach der
///    Ausfallwurf der passiven Objekte.
/// 2. Um 04:00: behobene Defekte nach `retain_closed_days` entfernen.
/// 3. Ablauf der Zuteilungen und Invariante `Underway` ⇒ `craft.job`
///    (Entwurf 6.3, 6.4).
/// 4. Eigentümer-Regel: Aufträge für gemeldete Defekte nach Fristablauf
///    (Entwurf 5.2).
/// 5. Zuteilung wartender Aufträge an Handwerker (Entwurf 6.3).
pub fn maintenance_tick(world: &mut World) {
    let now = world.resource::<Clock>().now;
    if !now.is_aligned(SimTime::NEEDS_PERIOD) {
        return;
    }
    if let Some(slot) = daily_wear_slot(now) {
        crate::trace_span!("maintenance_daily_wear");
        daily_wear(world, slot);
    }
    if now.tick_of_day() == DAILY_WEAR_START {
        prune_closed(world, now);
    }
    let jobs = !world
        .resource::<crate::craft::CraftJobs>()
        .active
        .is_empty();
    if jobs {
        crate::craft::expire_assignments(world, now);
    }
    if !world.resource::<Defects>().open.is_empty() {
        crate::craft::owner_orders(world, now);
    }
    if !world
        .resource::<crate::craft::CraftJobs>()
        .active
        .is_empty()
    {
        crate::craft::assign_jobs(world, now);
        crate::craft::outside_repairs(world, now);
    }
}

/// Schritt 1: Tagesverschleiß der Staffel `slot` und Ausfallwurf der
/// passiven Objekte, nach `ObjectId`.
fn daily_wear(world: &mut World, slot: usize) {
    let ids = world.resource::<WearSlots>().0[slot].clone();
    let mut failed = Vec::new();
    for id in ids {
        let Some(&entity) = world.resource::<ObjectIndex>().0.get(&id) else {
            continue;
        };
        let Some(spec) = world
            .get::<SmartObject>(entity)
            .and_then(|o| world.resource::<WearCatalog>().0.get(&o.type_id).copied())
        else {
            continue;
        };
        let Some(mut state) = world.get_mut::<ObjectState>(entity) else {
            continue;
        };
        state.condition_milli = state.condition_milli.saturating_sub(spec.per_day_milli);
        if spec.passive() && failure_roll_state(&mut state, &spec) {
            state.set_flag(BROKEN_FLAG, true);
            failed.push(id);
        }
    }
    if failed.is_empty() {
        return;
    }
    for id in failed {
        register_failure(world, id, FailureOrigin::Day);
    }
    // `Periodic` läuft nach der Sammelstelle der Schlangen.
    crate::queues::settle_queues(world);
}

/// Schritt 2: behobene Defekte nach der Aufbewahrungszeit entfernen; die
/// Zähler bleiben.
fn prune_closed(world: &mut World, now: SimTime) {
    let retain = world.resource::<MaintenanceRules>().retain_closed_ticks;
    let mut defects = world.resource_mut::<Defects>();
    if defects.closed.is_empty() {
        return;
    }
    defects
        .closed
        .retain(|_, d| d.fixed_at.is_none_or(|t| t.ticks() + retain > now.ticks()));
}

#[cfg(test)]
mod tests;
