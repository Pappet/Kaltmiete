//! Vertretung (Issue #170 Teil B, Notiz 0094): Fällt das ganze Personal eines Betriebs aus,
//! kommt eine Tagesaushilfe aus den Arbeitslosen des Viertels.
//!
//! [`cover`] läuft vor jedem Bau eines Betriebstags, also nach einer Krankmeldung, nach einem
//! Wegzug und um 04:00 für morgen, auch wenn jemand morgen auszieht (Notiz 0080). Bliebe der
//! Laden sonst zu, teilt es jemanden ein. Seine eigene Rolle behält er; bis zum Ende der Schicht gilt die des Betriebs ([`current_role`],
//! gelesen über `ai::agent_role`). Türen, Theken, Aktionswahl und Rufe brauchen deshalb keine
//! Sonderregel.
//!
//! Der Spieler kann so eine Schicht am Schwarzen Brett übernehmen ([`offer`], [`take`]). Nimmt
//! er sie nicht, kommt einfach, wer eingeteilt ist. Wo gebacken wird, kommt die Aushilfe auch
//! dann, und er hat nur die Kasse: Backen kann er von Hand nicht.
//!
//! Ohne Ausfall ist [`Substitutes`] leer, und kein Hash ändert sich.

use super::{
    BusinessCatalog, BusinessRules, BusinessSpec, Businesses, at_minute, business_staff,
    closed_today, is_absent, minute_ceil, plan_day, rebuild_business, refresh_derived, shift_over,
};
use crate::ai::{Location, PlaceIndex};
use crate::climate::is_asleep;
use crate::components::Agent;
use crate::day_plan::generate_day_plan;
use crate::day_plan::{BlockHardness, BlockKind, DayPlan, DayPlans, Role, RoleCatalog};
use crate::determinism::StateHasher;
use crate::economy::{AccountId, BookingPurpose, Bookings, Ledger, Party, household_account, post};
use crate::execution::{CurrentTask, schedule_wake};
use crate::goods::BusinessStaff;
use crate::player::{self, GigKind, PlayerEventKind, autopilot, gig, job};
use crate::population::{HouseholdMember, Households};
use crate::rent::moving_day::moves_on;
use crate::scheduler::AgentIndex;
use crate::status::{StatusCatalog, StatusEffects};
use crate::world::{Clock, SimWorld, WorldSeed};
use bevy_ecs::prelude::*;
use city_content::{IncomeKind, RoleDef, Supply};
use city_core::{AgentId, Money, PlaceId, SimTime, Weekday};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Vertretungen im ganzen Viertel. Teil von [`Businesses`] und damit des Zustands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Substitutes {
    /// Eingeteilte und laufende Schichten, je Person höchstens eine.
    pub active: BTreeMap<AgentId, Stint>,
    /// Betriebe, deren letzte Stammkraft weggezogen ist. Ein Betrieb, der nie Personal hatte,
    /// steht hier nicht und bleibt zu.
    pub vacant: BTreeSet<AccountId>,
    /// Nur Betriebe, in denen schon jemand eingesprungen ist.
    pub counters: BTreeMap<AccountId, SubstituteCounters>,
}

/// Eine Schicht als Vertretung.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stint {
    pub business: AccountId,
    /// Rolle im Betrieb mit dem Arbeitsort dort.
    pub role: Role,
    pub start: SimTime,
    pub end: SimTime,
    /// Öffnet der Betrieb wegen dieser Schicht? Nein nur für den Spieler an der Kasse, wo
    /// daneben eine Aushilfe backt.
    pub covers: bool,
    /// Seit wann er da ist; gezählt wird ab Schichtbeginn.
    pub since: Option<SimTime>,
    /// Ticks, die er davor schon da war.
    pub worked: u64,
    /// Seit wann er fehlt, frühestens ab Schichtbeginn; gilt ohne `since`.
    pub left: SimTime,
}

/// Kennzahlen eines Betriebs (Zustand, nur hochzählend).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubstituteCounters {
    /// Beendete Schichten, in denen jemand gearbeitet hat.
    pub shifts: u64,
    /// Lohn dafür.
    pub wages: Money,
}

impl Substitutes {
    /// Schreibt nichts, solange nie Personal ausfiel.
    pub(super) fn hash_into(&self, h: &mut StateHasher) {
        if *self == Self::default() {
            return;
        }
        h.write_str("substitutes");
        h.write_u64(self.active.len() as u64);
        for (agent, stint) in &self.active {
            h.write_u64(u64::from(agent.raw()));
            stint.business.hash_into(h);
            h.write_str(&stint.role.role_id);
            let place = stint.role.workplace;
            h.write_u64(place.map_or(0, |p| u64::from(p.raw()) + 1));
            h.write_u64(stint.start.ticks());
            h.write_u64(stint.end.ticks());
            h.write_u64(u64::from(stint.covers));
            h.write_u64(stint.since.map_or(0, |at| at.ticks() + 1));
            h.write_u64(stint.worked);
            h.write_u64(stint.left.ticks());
        }
        h.write_u64(self.vacant.len() as u64);
        for business in &self.vacant {
            business.hash_into(h);
        }
        h.write_u64(self.counters.len() as u64);
        for (business, counters) in &self.counters {
            business.hash_into(h);
            h.write_u64(counters.shifts);
            h.write_u64(counters.wages.cents() as u64);
        }
    }
}

fn substitutes(world: &World) -> &Substitutes {
    &world.resource::<Businesses>().substitutes
}

fn substitutes_mut(world: &mut World) -> Mut<'_, Substitutes> {
    world
        .resource_mut::<Businesses>()
        .map_unchanged(|b| &mut b.substitutes)
}

fn entity_of(world: &World, id: AgentId) -> Option<Entity> {
    world.resource::<AgentIndex>().0.get(&id).copied()
}

fn role_def<'w>(world: &'w World, role_id: &str) -> Option<&'w RoleDef> {
    world.resource::<RoleCatalog>().roles.get(role_id)
}

/// Seine Schicht als Vertretung, eingeteilt oder laufend.
pub(crate) fn stint_of(world: &World, entity: Entity) -> Option<&Stint> {
    let active = &substitutes(world).active;
    if active.is_empty() {
        return None;
    }
    active.get(&world.get::<Agent>(entity)?.id)
}

/// Rolle, nach der er gerade lebt: die der Vertretung, sonst seine eigene. Lohn und neue
/// Tagespläne folgen weiter der eigenen.
pub(crate) fn current_role(world: &World, entity: Entity) -> Option<&Role> {
    let stint = stint_of(world, entity).map(|s| &s.role);
    stint.or_else(|| world.get::<Role>(entity))
}

/// Dienstzeiten, mit denen der Betrieb an `day` rechnet.
pub(super) fn duty(
    world: &World,
    account: &AccountId,
    day: u64,
) -> impl Iterator<Item = (AgentId, (SimTime, SimTime))> {
    let active = substitutes(world).active.iter();
    active
        .filter(move |(_, s)| s.covers && s.business == *account && s.start.day() == day)
        .map(|(&agent, s)| (agent, (s.start, s.end)))
}

// ---------------------------------------------------------------------------
// Einteilen
// ---------------------------------------------------------------------------

/// Sorgt dafür, dass `account` an `day` öffnen kann: Fällt das ganze Personal durch Krankheit
/// oder Auszug aus, teilt es eine Aushilfe ein. Wer eingeteilt ist, bleibt es.
pub(super) fn cover(world: &mut World, account: &AccountId, day: u64) {
    let Some(spec) = world.resource::<BusinessCatalog>().0.get(account).cloned() else {
        return;
    };
    let regulars = business_staff(world, &spec);
    if !regulars.is_empty() && substitutes(world).vacant.contains(account) {
        substitutes_mut(world).vacant.remove(account);
    }
    let absent = |&(_, e): &(AgentId, Entity)| is_absent(world, e, day);
    // Arbeiten die Stammkräfte an verschiedenen Tagen, fehlt nach einem Auszug nur ein Teil der
    // Woche (Kneipe, Notiz 0107).
    let weekday = Weekday::from_day_index(day);
    let on_duty = |&(_, e): &(AgentId, Entity)| {
        let role = world.get::<Role>(e);
        let def = role.and_then(|r| role_def(world, &r.role_id));
        def.is_some_and(|def| def.shift_for(weekday).is_some())
    };
    let gap = !regulars.is_empty() && !regulars.iter().any(on_duty);
    let missing = gap || regulars.iter().any(absent) || substitutes(world).vacant.contains(account);
    if !missing
        || duty(world, account, day).next().is_some()
        || !closed_today(&spec, &plan_day(world, account, day, false))
    {
        return;
    }
    let Some((agent, stint)) = choose(world, account, &spec, day) else {
        return;
    };
    assign(world, agent, stint);
}

/// Wer einspringt, mit seiner Schicht: reihum nach Spieltag unter allen, die können.
fn choose(
    world: &World,
    account: &AccountId,
    spec: &BusinessSpec,
    day: u64,
) -> Option<(AgentId, Stint)> {
    // Die Rolle, die an dem Tag Dienst hätte.
    let weekday = Weekday::from_day_index(day);
    let mut roles = spec.def.staff_roles.iter();
    let role_id =
        roles.find(|id| role_def(world, id).is_some_and(|def| def.shift_for(weekday).is_some()))?;
    let role = Role {
        role_id: role_id.clone(),
        workplace: workplace(world, spec, role_def(world, role_id)?),
    };
    let district = district_of(world, spec)?;
    let able: Vec<(AgentId, Stint)> = (world.resource::<AgentIndex>().0.iter())
        .filter(|&(&id, &entity)| is_available(world, id, entity, district, day))
        .filter_map(|(&id, _)| {
            let (start, end) = shift_hours(world, id, &role, day)?;
            Some((id, Stint::new(account.clone(), role.clone(), start, end)))
        })
        .collect();
    let turn = usize::try_from(day).unwrap_or(0) % able.len().max(1);
    able.into_iter().nth(turn)
}

impl Stint {
    fn new(business: AccountId, role: Role, start: SimTime, end: SimTime) -> Self {
        Self {
            business,
            role,
            start,
            end,
            covers: true,
            since: None,
            worked: 0,
            left: start,
        }
    }
}

fn district_of<'w>(world: &'w World, spec: &BusinessSpec) -> Option<&'w str> {
    let places = world.resource::<PlaceIndex>();
    places.district_id(*spec.places.first()?)
}

/// Arbeitsort einer Rolle im Betrieb.
fn workplace(world: &World, spec: &BusinessSpec, def: &RoleDef) -> Option<PlaceId> {
    let places = world.resource::<PlaceIndex>();
    let kind = def.workplace_kind.as_deref()?;
    let mut own = spec.places.iter().copied();
    own.find(|&p| places.meta(p).is_some_and(|m| m.kind == kind))
}

/// Kann er einspringen? Arbeitslos (Rolle ohne Schicht und Rente), aus demselben Viertel, nicht
/// so krank, dass er sich krankmelden würde, an dem Tag nicht beim Auszug und noch nirgends
/// eingeteilt. Der Spieler wird nie eingeteilt, er sucht sich den Aushang aus.
fn is_available(world: &World, id: AgentId, entity: Entity, district: &str, day: u64) -> bool {
    let role = world.get::<Role>(entity);
    let unemployed = role
        .and_then(|r| role_def(world, &r.role_id))
        .is_some_and(|def| def.shifts.is_empty() && def.income == IncomeKind::Wage);
    let household = world.get::<HouseholdMember>(entity).map(|m| m.0);
    let lives_here = household
        .and_then(|hh| world.resource::<Households>().0.get(&hh))
        .is_some_and(|hh| hh.district == district);
    let plans = world.get::<DayPlans>(entity);
    unemployed
        && lives_here
        && !player::is_player(world, entity)
        && !substitutes(world).active.contains_key(&id)
        && plans.is_some_and(|p| p.for_day(day).is_some())
        && !is_too_sick(world, entity)
        && !moves_on(world, entity, day)
}

fn is_too_sick(world: &World, entity: Entity) -> bool {
    let catalog = &world.resource::<StatusCatalog>().0;
    let effects = world.get::<StatusEffects>(entity);
    effects.is_some_and(|e| {
        e.active.iter().any(|(id, active)| {
            let from = catalog.get(id).and_then(|def| def.sick_leave_from);
            active.sick_note || from.is_some_and(|from| active.intensity >= from)
        })
    })
}

/// Tagesplan von `id` an `day` in der Rolle `def`.
fn plan_as(world: &World, id: AgentId, day: u64, def: &RoleDef) -> DayPlan {
    generate_day_plan(world.resource::<WorldSeed>().0, id, day, def)
}

/// Schicht von `id` in `role` an `day`, frühestens `substitute_lead` nach jetzt. `None` ohne
/// Schicht an dem Tag oder wenn keine Stunde mehr übrig bliebe.
fn shift_hours(world: &World, id: AgentId, role: &Role, day: u64) -> Option<(SimTime, SimTime)> {
    let plan = plan_as(world, id, day, role_def(world, &role.role_id)?);
    let mut work = (plan.blocks.iter())
        .filter(|b| b.kind == BlockKind::Work && b.hardness == BlockHardness::Hard);
    let first = work.next()?;
    let last = work.next_back().unwrap_or(first);
    let now = world.resource::<Clock>().now;
    let lead = world.resource::<BusinessRules>().substitute_lead_ticks;
    let soonest = if day == now.day() {
        at_minute(day, minute_ceil(now)) + lead
    } else {
        SimTime::ZERO
    };
    let start = at_minute(day, first.start_minute).max(soonest);
    let end = at_minute(day, last.end_minute);
    (start.ticks() + SimTime::TICKS_PER_HOUR <= end.ticks()).then_some((start, end))
}

/// Gibt `id` die Schicht: Rechte, Tagesplan und, wenn er schläft, den Wecker dafür.
fn assign(world: &mut World, id: AgentId, stint: Stint) {
    let Some(entity) = entity_of(world, id) else {
        return;
    };
    if stint.covers {
        enlist(world, id, &stint);
    }
    substitutes_mut(world).active.insert(id, stint);
    if world.get::<DayPlans>(entity).is_none() {
        world.entity_mut(entity).insert(DayPlans::default());
    }
    apply_plan(world, id, entity);
    if player::by_hand(world, entity) {
        return;
    }
    let now = world.resource::<Clock>().now;
    if is_asleep(world, entity) {
        crate::objects::wake_for_work(world, entity);
    } else if world.get::<CurrentTask>(entity).is_none() {
        schedule_wake(world, id, entity, now + 1);
    }
}

/// Führt ihn als Personal des Betriebs (abgeleitet, [`BusinessStaff`]).
pub(crate) fn enlist(world: &mut World, id: AgentId, stint: &Stint) {
    world.resource_scope(|world, mut staff: Mut<BusinessStaff>| {
        if let Some(def) = role_def(world, &stint.role.role_id) {
            staff.insert(world.resource::<PlaceIndex>(), id, (&stint.role, def));
        }
    });
}

/// Trägt seine Schicht in den Tagesplan ein; auch nachdem der neu entstand.
pub(crate) fn apply_plan(world: &mut World, id: AgentId, entity: Entity) {
    let Some(stint) = stint_of(world, entity).cloned() else {
        return;
    };
    let Some(def) = role_def(world, &stint.role.role_id) else {
        return;
    };
    let day = stint.start.day();
    let mut plan = plan_as(world, id, day, def);
    let minute = |at: SimTime| {
        u16::try_from(at.tick_of_day() / SimTime::TICKS_PER_MINUTE).expect("Minute des Tages")
    };
    plan.set_work_hours(minute(stint.start), minute(stint.end));
    if let Some(mut plans) = world.get_mut::<DayPlans>(entity) {
        plans.insert(plan);
    }
}

// ---------------------------------------------------------------------------
// Verlauf und Ende
// ---------------------------------------------------------------------------

/// Beginn, Anwesenheit und Ende der Schichten. Läuft direkt nach `business_tick`: Dann ist
/// gehaltenes Personal schon freigegeben. Der Ort ändert sich nur in gerechneten Ticks, Beginn,
/// Ende und Frist nennt [`next_due`].
pub(crate) fn substitute_tick(world: &mut World) {
    let ids: Vec<AgentId> = substitutes(world).active.keys().copied().collect();
    if ids.is_empty() {
        return;
    }
    let now = world.resource::<Clock>().now;
    for id in ids {
        let Some(entity) = entity_of(world, id) else {
            continue;
        };
        let Some(stint) = stint_of(world, entity).cloned() else {
            continue;
        };
        if now < stint.start {
            continue;
        }
        if now >= stint.end {
            // Solange Kundschaft da ist, bleibt er wie anderes Personal.
            if !is_held(world, id) {
                finish(world, id, entity, stint.end);
            }
            continue;
        }
        let here = world.get::<Location>(entity).map(|l| l.place);
        let there = here.is_some_and(|p| works_at(world, &stint, p));
        let mine = player::is_player(world, entity);
        if mine && now == stint.start {
            let ends_at = stint.end;
            job::answer(
                world,
                entity,
                PlayerEventKind::ShiftStarted {
                    ends_at,
                    here: there,
                },
            );
        }
        if there != stint.since.is_some() {
            let mut active = substitutes_mut(world);
            let stint = active.active.get_mut(&id).expect("eben gelesen");
            match stint.since.take() {
                Some(since) => {
                    stint.worked += now.ticks() - since.ticks();
                    stint.left = now;
                }
                None => stint.since = Some(now),
            }
        } else if mine && !there && now >= missed_at(world, &stint) {
            // Er kommt nicht: Jetzt sucht der Betrieb doch jemand anderen.
            let kind = GigKind::Shift;
            job::answer(world, entity, PlayerEventKind::GigExpired { kind });
            quit(world, id, entity, now + 1);
        }
    }
    crate::queues::settle_queues(world);
}

/// Frühester Tick ab `now`, den der Ereignissprung für die Vertretungen rechnen muss.
pub(crate) fn next_due(world: &World, now: SimTime) -> Option<SimTime> {
    let due = substitutes(world).active.iter().filter_map(|(&id, stint)| {
        if now <= stint.start {
            return Some(stint.start);
        }
        // Danach wird er noch gehalten; die Freigabe rechnet der Betrieb.
        let end = (now <= stint.end).then_some(stint.end)?;
        let mine = entity_of(world, id).is_some_and(|e| player::is_player(world, e));
        let missed = (mine && stint.since.is_none()).then(|| missed_at(world, stint).max(now));
        Some(missed.map_or(end, |at| at.min(end)))
    });
    due.min()
}

/// Ab wann der Betrieb nicht mehr auf ihn wartet.
fn missed_at(world: &World, stint: &Stint) -> SimTime {
    stint.left + world.resource::<BusinessRules>().substitute_wait_ticks
}

fn is_held(world: &World, id: AgentId) -> bool {
    let mut states = world.resource::<Businesses>().by_account.values();
    states.any(|s| s.held.contains_key(&id))
}

/// Ist `place` in der Einheit des Betriebs?
fn works_at(world: &World, stint: &Stint, place: PlaceId) -> bool {
    let catalog = &world.resource::<BusinessCatalog>().0;
    let spec = catalog.get(&stint.business);
    spec.is_some_and(|spec| spec.places.contains(&place))
}

/// Beendet die Schicht zum Zeitpunkt `until` und zahlt sie aus. Danach ist er wieder, wer er
/// war, und geht aus dem geschlossenen Laden.
fn finish(world: &mut World, id: AgentId, entity: Entity, until: SimTime) {
    let Some(stint) = remove(world, id) else {
        return;
    };
    let pay = settle(world, id, entity, &stint, until);
    if player::is_player(world, entity) {
        gig::clear_mail(world);
        if pay.is_positive() {
            job::answer(world, entity, PlayerEventKind::GigPaid { wage: pay });
        }
        // Von Hand hat er ohne Stelle keinen Tagesplan.
        if player::by_hand(world, entity) && world.get::<Role>(entity).is_none() {
            world.entity_mut(entity).remove::<DayPlans>();
        }
    }
    shift_over(world, &stint.business, id, entity);
}

/// Beendet sie vorzeitig: Der Rest des Tages läuft wieder nach seinem eigenen Plan.
fn finish_early(world: &mut World, id: AgentId, entity: Entity, now: SimTime) {
    let Some(day) = stint_of(world, entity).map(|s| s.start.day()) else {
        return;
    };
    finish(world, id, entity, now);
    let own = autopilot::plan_role(world, entity).map(|def| plan_as(world, id, day, def));
    if let (Some(own), Some(mut plans)) = (own, world.get_mut::<DayPlans>(entity)) {
        plans.insert(own);
    }
    if !player::by_hand(world, entity) && world.get::<CurrentTask>(entity).is_none() {
        schedule_wake(world, id, entity, now + 1);
    }
}

/// Er hört auf, und der Betrieb sucht für den Rest jemand anderen. `from` wie in
/// [`refresh_derived`].
fn quit(world: &mut World, id: AgentId, entity: Entity, from: SimTime) {
    let now = world.resource::<Clock>().now;
    let business = stint_of(world, entity).map(|s| s.business.clone());
    finish_early(world, id, entity, now);
    if let Some(business) = business {
        rebuild_business(world, &business);
        refresh_derived(world, from);
    }
}

fn remove(world: &mut World, id: AgentId) -> Option<Stint> {
    let stint = substitutes_mut(world).active.remove(&id)?;
    if stint.covers {
        world.resource_mut::<BusinessStaff>().remove(id);
    }
    Some(stint)
}

/// Zahlt dem Haushalt vom Konto des Betriebs, was er bis `until` gearbeitet hat: denselben
/// Anteil am Wochenlohn der Rolle wie bei der festen Stelle.
fn settle(world: &mut World, id: AgentId, entity: Entity, stint: &Stint, until: SimTime) -> Money {
    let since = stint.since.map_or(until, |since| since.min(until));
    let worked = stint.worked + (until.ticks() - since.ticks());
    let wage = role_def(world, &stint.role.role_id).map(|def| job::wage(def, worked));
    let household = household_account(world, entity);
    let (Some(wage), Some(household)) = (wage.filter(|w| w.is_positive()), household) else {
        return Money::ZERO;
    };
    let now = world.resource::<Clock>().now;
    let booked = world.resource_scope(|world, mut ledger: Mut<Ledger>| {
        let mut log = world.resource_mut::<Bookings>();
        post(
            &mut ledger,
            &mut log,
            now,
            Party::Account(stint.business.clone()),
            Party::Account(household),
            wage,
            BookingPurpose::Wage(id),
        )
    });
    // Betriebe dürfen ins Minus; scheitern kann es nur an einem fehlenden Konto.
    debug_assert!(booked.is_ok(), "Lohn der Vertretung: {booked:?}");
    if booked.is_err() {
        return Money::ZERO;
    }
    let mut state = substitutes_mut(world);
    let counters = state.counters.entry(stint.business.clone()).or_default();
    counters.shifts += 1;
    counters.wages += wage;
    wage
}

/// Er fällt an `day` aus, krank oder wegen seines Auszugs. Den Betrieb baut der Aufrufer neu;
/// dabei findet sich jemand anderes.
pub(super) fn called_off(world: &mut World, id: AgentId, day: u64) {
    let Some(entity) = entity_of(world, id) else {
        return;
    };
    if stint_of(world, entity).is_none_or(|s| s.start.day() != day) {
        return;
    }
    job::answer(world, entity, PlayerEventKind::ShiftSick);
    let now = world.resource::<Clock>().now;
    finish(world, id, entity, now);
}

/// Er zieht weg, bevor sein Haushalt aufgelöst wird: Was er bis jetzt gearbeitet hat, bekommt
/// er noch. Seinen Betrieb baut `business::staff_left` neu.
pub(crate) fn on_agent_removed(world: &mut World, id: AgentId, entity: Entity) {
    if let Some(stint) = remove(world, id) {
        let now = world.resource::<Clock>().now;
        settle(world, id, entity, &stint, now.min(stint.end));
    }
}

/// Die letzte Stammkraft von `account` ist weg: Ab jetzt kommt jeden Tag eine Aushilfe.
pub(super) fn note_vacancy(world: &mut World, account: &AccountId) {
    let catalog = &world.resource::<BusinessCatalog>().0;
    let empty = (catalog.get(account)).is_some_and(|spec| business_staff(world, spec).is_empty());
    if empty {
        substitutes_mut(world).vacant.insert(account.clone());
    }
}

// ---------------------------------------------------------------------------
// Aushang für den Spieler
// ---------------------------------------------------------------------------

/// Eine Schicht, die der Spieler übernehmen kann.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Offer {
    /// Die eingeteilte Aushilfe.
    agent: AgentId,
    stint: Stint,
}

/// Der Aushang: die nächste eingeteilte Schicht im Viertel `district`, bis `substitute_lead`
/// vor ihrem Beginn. Danach macht sie die Aushilfe.
pub(crate) fn offer(world: &World, district: &str) -> Option<Offer> {
    let active = &substitutes(world).active;
    let offers = active.iter().filter(|(_, s)| s.covers);
    let offers = offers.filter_map(|(&agent, stint)| {
        let spec = world.resource::<BusinessCatalog>().0.get(&stint.business)?;
        let here = district_of(world, spec) == Some(district);
        let stint = for_player(world, spec, stint).filter(|_| here)?;
        let now = world.resource::<Clock>().now;
        (now < deadline(world, &stint)).then_some(Offer { agent, stint })
    });
    offers.min_by_key(|o| (o.stint.start, o.stint.business.clone()))
}

/// Bis wann er `stint` noch übernehmen kann.
fn deadline(world: &World, stint: &Stint) -> SimTime {
    let lead = world.resource::<BusinessRules>().substitute_lead_ticks;
    SimTime(stint.start.ticks().saturating_sub(lead))
}

/// Was er von der Schicht `stint` übernähme: alles, und wo gebacken wird, die offene Stelle an
/// der Kasse, wenn sie an dem Tag Schicht hat.
fn for_player(world: &World, spec: &BusinessSpec, stint: &Stint) -> Option<Stint> {
    let bakes = spec
        .def
        .assortment
        .iter()
        .any(|o| o.supply == Supply::Produced);
    if !bakes {
        let (role, business) = (stint.role.clone(), stint.business.clone());
        return Some(Stint::new(business, role, stint.start, stint.end));
    }
    let role_id = &spec.def.openings.first()?.role;
    let def = role_def(world, role_id)?;
    let (start, end) = job::shift_of(def, stint.start.day())?;
    let role = Role {
        role_id: role_id.clone(),
        workplace: workplace(world, spec, def),
    };
    Some(Stint {
        covers: false,
        ..Stint::new(stint.business.clone(), role, start, end)
    })
}

/// Der Spieler übernimmt den Aushang. Ersetzt er die Aushilfe, hat die wieder frei.
pub(crate) fn take(world: &mut World, id: AgentId, offer: Offer) {
    let Offer { agent, stint } = offer;
    let now = world.resource::<Clock>().now;
    let business = stint.business.clone();
    if stint.covers
        && let Some(entity) = entity_of(world, agent)
    {
        finish_early(world, agent, entity, now);
    }
    assign(world, id, stint);
    rebuild_business(world, &business);
    refresh_derived(world, now);
}

/// Der Spieler gibt sie zurück, auch mittendrin. Für die Zeit bis jetzt gibt es Lohn.
pub(crate) fn give_back(world: &mut World, id: AgentId, entity: Entity) {
    let now = world.resource::<Clock>().now;
    quit(world, id, entity, now);
}

/// Eine Schicht, wie Brett, Post und Meldungen sie nennen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShiftView {
    pub shop: PlaceId,
    pub start: SimTime,
    pub end: SimTime,
    /// Lohn, wenn er die ganze Zeit da ist.
    pub wage: Money,
    /// Bis wann man sie annehmen kann.
    pub until: SimTime,
}

fn view(world: &World, stint: &Stint) -> Option<ShiftView> {
    let def = role_def(world, &stint.role.role_id)?;
    Some(ShiftView {
        shop: stint.role.workplace?,
        start: stint.start,
        end: stint.end,
        wage: job::wage(def, stint.end.ticks() - stint.start.ticks()),
        until: deadline(world, stint),
    })
}

impl Offer {
    pub(crate) fn view(&self, world: &World) -> Option<ShiftView> {
        view(world, &self.stint)
    }
}

/// Die Schicht, die er übernommen hat.
pub(crate) fn taken(world: &World, entity: Entity) -> Option<ShiftView> {
    view(world, stint_of(world, entity)?)
}

impl SimWorld {
    /// Rolle, die `agent` gerade vertritt oder für die er schon eingeteilt ist.
    pub fn substitute_role(&self, agent: AgentId) -> Option<&str> {
        let stint = substitutes(self.world()).active.get(&agent)?;
        Some(&stint.role.role_id)
    }
}

#[cfg(test)]
mod tests;
