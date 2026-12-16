//! Betriebe (Issue #51, Umsetzungsplan 2.5): Kundenfenster aus Öffnungszeiten
//! und Dienst des Personals, Fahrplan der Betriebsereignisse und der
//! periodische Takt `business_tick`.
//!
//! Ein Betrieb ist eine Ladeneinheit mit Verweis auf einen Betriebstyp
//! (`UnitDef::business`). Je Spieltag (höchstens heute und morgen) hält
//! [`Businesses`] die Kundenfenster jedes Verkaufsraums mit ihrer Phase und
//! die Dienstzeiten des passenden Personals; das geht in den Zustands-Hash.
//! Abgeleitet und **nicht** im Hash sind [`BusinessCatalog`] (aus dem
//! Content), [`CustomerHoursView`] (liest jede Zugangsprüfung mit Uhrzeit)
//! und [`BusinessSchedule`] (früher Ausstieg von [`business_tick`]); beide
//! letzteren werden nach jeder Änderung an `Businesses` neu gebaut und sind
//! deshalb im vollen Lauf und mit Ereignissprung gleich.
//!
//! Fenster entstehen aus den **unverlängerten** Plänen
//! ([`generate_day_plan`]), nicht aus den lebenden `DayPlans`: Ein späteres
//! Halten des Personals verlängert lebende Pläne, und das Fenster soll nicht
//! mitwachsen (Entwurf 1.3).

use crate::day_plan::{
    BlockHardness, BlockKind, DAY_PLAN_SPREAD_TICKS, DAY_PLAN_START_TICK_OF_DAY, Role, RoleCatalog,
    generate_day_plan,
};
use crate::determinism::StateHasher;
use crate::economy::AccountId;
use crate::goods::BusinessStaff;
use crate::scheduler::AgentIndex;
use crate::world::{Clock, WorldSeed};
use bevy_ecs::prelude::*;
use city_content::{
    AccessRule, BusinessDef, CustomerHours, CustomerWindow, OpeningHours, Registry, UnitKind,
};
use city_core::{AgentId, PlaceId, SimTime};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Abgeleitet aus dem Content (nicht im Hash)
// ---------------------------------------------------------------------------

/// Betriebe nach Konto, beim Bevölkern aus `UnitDef::business` gebaut.
#[derive(Resource, Clone, Debug, Default)]
pub struct BusinessCatalog(pub BTreeMap<AccountId, BusinessSpec>);

/// Ein Betrieb im Viertel: Betriebstyp, Einheit und ihre Orte.
#[derive(Clone, Debug)]
pub struct BusinessSpec {
    pub def: BusinessDef,
    /// ID der Ladeneinheit.
    pub unit: String,
    /// Alle Orte der Einheit, nach `PlaceId`.
    pub places: Vec<PlaceId>,
    /// Verkaufsräume (öffentlich mit Öffnungszeiten) mit ihren Öffnungszeiten.
    pub sales: BTreeMap<PlaceId, OpeningHours>,
}

/// Balance-Werte der Betriebe in Ticks (`balance.ron`, Abschnitt `businesses`).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BusinessRules {
    /// Letzter Einlass vor Ladenschluss.
    pub last_entry_ticks: u64,
    /// Toleranz beim Öffnen (Entwurf 1.3, M7).
    pub open_tolerance_ticks: u64,
}

impl BusinessRules {
    pub fn from_registry(registry: &Registry) -> Self {
        let b = &registry.balance.businesses;
        Self {
            last_entry_ticks: u64::from(b.last_entry_minutes) * SimTime::TICKS_PER_MINUTE,
            open_tolerance_ticks: u64::from(b.open_tolerance_minutes) * SimTime::TICKS_PER_MINUTE,
        }
    }
}

/// Kundenfenster aller Betriebe, abgeleitet aus [`Businesses`] und **nicht**
/// im Hash. Wird nach jeder Änderung der Betriebstage neu gebaut; das `Arc`
/// macht das Klonen eines `AccessContext` je Kandidatenort billig.
#[derive(Resource, Clone, Debug, Default)]
pub struct CustomerHoursView(pub Arc<CustomerHours>);

impl CustomerHoursView {
    /// Für einen Zugangskontext: `None`, solange es keinen Betrieb gibt.
    pub(crate) fn for_access(&self) -> Option<Arc<CustomerHours>> {
        (!self.0.is_empty()).then(|| Arc::clone(&self.0))
    }
}

/// Nächster Tick mit Betriebsereignis ab der letzten Änderung (früher
/// Ausstieg von [`business_tick`], Entwurf 1.4). Abgeleitet: nach jeder
/// Änderung an [`Businesses`] neu berechnet.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BusinessSchedule {
    pub next: Option<SimTime>,
}

// ---------------------------------------------------------------------------
// Zustand (im Hash)
// ---------------------------------------------------------------------------

/// Zustand aller Betriebe, nach Konto. Geht in den Zustands-Hash.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Businesses {
    pub by_account: BTreeMap<AccountId, BusinessState>,
}

/// Zustand eines Betriebs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BusinessState {
    /// Öffnungsplan je Spieltag (höchstens heute und morgen).
    pub days: BTreeMap<u64, BusinessDay>,
    /// Kennzahlen, nur hochzählend.
    pub counters: BusinessCounters,
}

/// Öffnungsplan eines Betriebs für einen Spieltag.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BusinessDay {
    pub day: u64,
    /// Kundenfenster je Verkaufsraum mit Phase, nach Beginn sortiert.
    pub windows: BTreeMap<PlaceId, Vec<WindowState>>,
    /// Unverlängerte Dienstzeiten des passenden Personals (harte
    /// Arbeitsblöcke), je Agent nach Beginn sortiert.
    pub duty: BTreeMap<AgentId, Vec<(SimTime, SimTime)>>,
}

/// Ein Kundenfenster mit seiner Phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowState {
    pub window: CustomerWindow,
    pub phase: WindowPhase,
}

/// Phase eines Kundenfensters. Varianten nur anhängen; Hash über
/// [`WindowPhase::hash_tag`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowPhase {
    /// Vor dem Ladenschluss.
    Open,
    /// Ladenschluss ist gelaufen, das Personal wird noch gehalten (ab dem
    /// Ladenschluss-Commit).
    Closing,
    /// Abgeschlossen.
    Done,
}

impl WindowPhase {
    pub const fn hash_tag(self) -> u64 {
        match self {
            WindowPhase::Open => 0,
            WindowPhase::Closing => 1,
            WindowPhase::Done => 2,
        }
    }
}

/// Kennzahlen eines Betriebs (Zustand, nur hochzählend). Weitere Zähler
/// kommen mit Lieferung, Backen, Laufkundschaft und Ladenschluss dazu.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BusinessCounters {
    /// Abgeschlossene Kundenfenster (Ladenschlüsse).
    pub closings: u64,
    /// Tage, an denen ein Verkaufsraum offen gewesen wäre, aber kein
    /// Kundenfenster hatte („heute geschlossen“).
    pub closed_days: u64,
}

impl Businesses {
    /// Frühester Tick ab `now` (einschließlich) mit Betriebsereignis:
    /// Ladenschluss eines Fensters in Phase `Open` und der Bau des morgigen
    /// Tages (letzter Tick des 04:00-Planfensters). Nur Terme `>= now` aus
    /// nicht erledigten Fristen (W5). `None` ohne Betriebe.
    pub fn next_event_tick(&self, now: SimTime) -> Option<SimTime> {
        if self.by_account.is_empty() {
            return None;
        }
        let closes = self
            .by_account
            .values()
            .flat_map(|s| s.days.values())
            .flat_map(|d| d.windows.values().flatten())
            .filter(|w| w.phase == WindowPhase::Open && w.window.closes >= now)
            .map(|w| w.window.closes)
            .min();
        let build = next_build_tick(now);
        Some(closes.map_or(build, |c| c.min(build)))
    }

    /// Schreibt den Zustand in den Hash: je Betrieb nach Konto die Tage
    /// (Fenster mit Phase, Dienstzeiten) und die Zähler.
    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.by_account.len() as u64);
        for (account, state) in &self.by_account {
            account.hash_into(h);
            h.write_u64(state.days.len() as u64);
            for (day, plan) in &state.days {
                h.write_u64(*day);
                h.write_u64(plan.day);
                h.write_u64(plan.windows.len() as u64);
                for (place, windows) in &plan.windows {
                    h.write_u64(u64::from(place.raw()));
                    h.write_u64(windows.len() as u64);
                    for w in windows {
                        h.write_u64(w.window.opens.ticks());
                        h.write_u64(w.window.last_entry.ticks());
                        h.write_u64(w.window.closes.ticks());
                        h.write_u64(w.phase.hash_tag());
                    }
                }
                h.write_u64(plan.duty.len() as u64);
                for (agent, spans) in &plan.duty {
                    h.write_u64(u64::from(agent.raw()));
                    h.write_u64(spans.len() as u64);
                    for (from, to) in spans {
                        h.write_u64(from.ticks());
                        h.write_u64(to.ticks());
                    }
                }
            }
            let c = &state.counters;
            h.write_u64(c.closings);
            h.write_u64(c.closed_days);
        }
    }
}

// ---------------------------------------------------------------------------
// Fenster
// ---------------------------------------------------------------------------

/// Tick des Baus von morgen an Tag `day`: letzter Tick des 04:00-Planfensters.
/// Dann haben alle Agenten ihren Plan für morgen.
pub(crate) const fn build_tick(day: u64) -> SimTime {
    SimTime::from_ticks(
        day * SimTime::TICKS_PER_DAY + DAY_PLAN_START_TICK_OF_DAY + DAY_PLAN_SPREAD_TICKS - 1,
    )
}

/// Nächster Bau-Tick ab `now` (einschließlich).
fn next_build_tick(now: SimTime) -> SimTime {
    let today = build_tick(now.day());
    if now <= today {
        today
    } else {
        build_tick(now.day() + 1)
    }
}

/// Beginn des Spieltags `day` plus `minute` Spielminuten.
fn at_minute(day: u64, minute: u16) -> SimTime {
    SimTime::from_ticks(
        day * SimTime::TICKS_PER_DAY + u64::from(minute) * SimTime::TICKS_PER_MINUTE,
    )
}

/// Rein: Kundenfenster eines Verkaufsraums an `day` aus seinen Öffnungszeiten
/// und den Dienstzeiten des Personals (Schnitt der Öffnungszeit mit der
/// Vereinigung der Dienste; jedes zusammenhängende Stück ist ein Fenster).
/// Beginnt das erste Dienststück höchstens `open_tolerance` Ticks nach der
/// Öffnung, beginnt das erste Fenster mit der Öffnung. Öffnungszeiten über
/// Mitternacht weist die Ladeprüfung bei Betrieben ab.
pub(crate) fn customer_windows(
    hours: &OpeningHours,
    duty: &BTreeMap<AgentId, Vec<(SimTime, SimTime)>>,
    day: u64,
    last_entry: u64,
    open_tolerance: u64,
) -> Vec<CustomerWindow> {
    let weekday = SimTime::at(day, 0, 0).weekday();
    if !(hours.days.is_empty() || hours.days.contains(&weekday))
        || hours.open_minute >= hours.close_minute
    {
        return Vec::new();
    }
    let open = at_minute(day, hours.open_minute);
    let close = at_minute(day, hours.close_minute);
    // Vereinigung der Dienstzeiten.
    let mut spans: Vec<(SimTime, SimTime)> = duty.values().flatten().copied().collect();
    spans.sort();
    let mut union: Vec<(SimTime, SimTime)> = Vec::new();
    for (from, to) in spans {
        match union.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => union.push((from, to)),
        }
    }
    // Toleranz beim Öffnen: nur für das erste Stück, das in die Öffnungszeit
    // reicht.
    if let Some(first) = union.iter_mut().find(|(_, to)| *to > open)
        && first.0 > open
        && first.0.ticks() <= open.ticks() + open_tolerance
    {
        first.0 = open;
    }
    union
        .into_iter()
        .filter_map(|(from, to)| {
            let opens = from.max(open);
            let closes = to.min(close);
            (opens < closes).then(|| CustomerWindow {
                opens,
                last_entry: SimTime::from_ticks(
                    closes.ticks().saturating_sub(last_entry).max(opens.ticks()),
                ),
                closes,
            })
        })
        .collect()
}

/// Personal eines Betriebs: Rolle aus `staff_roles` **und** Arbeitsort in
/// der Einheit (M2; sonst mischte `BusinessStaff` die Kopien eines Viertels,
/// die dieselben Einheits-IDs haben). Nach `AgentId`.
fn business_staff(world: &World, spec: &BusinessSpec) -> Vec<(AgentId, Entity)> {
    let staff = world.resource::<BusinessStaff>();
    let index = &world.resource::<AgentIndex>().0;
    let candidates: BTreeSet<AgentId> = spec.sales.keys().flat_map(|&p| staff.at(p)).collect();
    candidates
        .into_iter()
        .filter_map(|agent| {
            let entity = *index.get(&agent)?;
            let role = world.get::<Role>(entity)?;
            let matches = spec.def.staff_roles.contains(&role.role_id)
                && role.workplace.is_some_and(|w| spec.places.contains(&w));
            matches.then_some((agent, entity))
        })
        .collect()
}

/// Rein bis auf das Lesen der Welt: Dienstzeiten und Kundenfenster des
/// Betriebs `account` an `day` aus den **unverlängerten** Plänen. Alle
/// Fenster in Phase `Open`.
pub(crate) fn plan_business_day(world: &World, account: &AccountId, day: u64) -> BusinessDay {
    let Some(spec) = world.resource::<BusinessCatalog>().0.get(account) else {
        return BusinessDay {
            day,
            ..BusinessDay::default()
        };
    };
    let seed = world.resource::<WorldSeed>().0;
    let roles = &world.resource::<RoleCatalog>().roles;
    let rules = *world.resource::<BusinessRules>();
    let mut duty = BTreeMap::new();
    for (agent, entity) in business_staff(world, spec) {
        let Some(def) = world
            .get::<Role>(entity)
            .and_then(|r| roles.get(&r.role_id))
        else {
            continue;
        };
        let plan = generate_day_plan(seed, agent, day, def);
        let spans: Vec<(SimTime, SimTime)> = plan
            .blocks
            .iter()
            .filter(|b| b.kind == BlockKind::Work && b.hardness == BlockHardness::Hard)
            .map(|b| (at_minute(day, b.start_minute), at_minute(day, b.end_minute)))
            .collect();
        if !spans.is_empty() {
            duty.insert(agent, spans);
        }
    }
    let windows = spec
        .sales
        .iter()
        .map(|(&place, hours)| {
            let windows = customer_windows(
                hours,
                &duty,
                day,
                rules.last_entry_ticks,
                rules.open_tolerance_ticks,
            )
            .into_iter()
            .map(|window| WindowState {
                window,
                phase: WindowPhase::Open,
            })
            .collect();
            (place, windows)
        })
        .collect();
    BusinessDay { day, windows, duty }
}

/// Wäre an `day` einer der Verkaufsräume offen gewesen, hat aber kein Fenster?
fn closed_today(spec: &BusinessSpec, plan: &BusinessDay) -> bool {
    let weekday = SimTime::at(plan.day, 0, 0).weekday();
    spec.sales.iter().any(|(place, hours)| {
        (hours.days.is_empty() || hours.days.contains(&weekday))
            && plan.windows.get(place).is_none_or(Vec::is_empty)
    })
}

/// Erstbau eines Tages (Bevölkern, Bau von morgen): Fenster, die schon vor
/// `now` endeten, sind erledigt; zählt „heute geschlossen“.
fn build_day(world: &mut World, account: &AccountId, day: u64, now: SimTime) {
    let mut plan = plan_business_day(world, account, day);
    for w in plan.windows.values_mut().flatten() {
        if w.window.closes < now {
            w.phase = WindowPhase::Done;
        }
    }
    let closed = world
        .resource::<BusinessCatalog>()
        .0
        .get(account)
        .is_some_and(|spec| closed_today(spec, &plan));
    let mut businesses = world.resource_mut::<Businesses>();
    let state = businesses.by_account.entry(account.clone()).or_default();
    if closed {
        state.counters.closed_days += 1;
    }
    state.days.insert(day, plan);
}

/// Neubau mitten im Tag (Spawn oder Wegzug von Personal, Entwurf 1.3, W4,
/// W5): Fenster in `Closing` oder `Done` bleiben. Neu berechnete Fenster, die
/// schon geendet haben, entfallen; endet dadurch das laufende Fenster, bleibt
/// es bis `now + 1` offen und schließt im Folgetick über den normalen
/// Ladenschluss. Fristen liegen danach nie vor `now`.
fn merge_rebuild(
    old: &[WindowState],
    fresh: Vec<CustomerWindow>,
    now: SimTime,
) -> Vec<WindowState> {
    let next = now + 1;
    let mut out: Vec<WindowState> = old
        .iter()
        .filter(|w| w.phase != WindowPhase::Open)
        .copied()
        .collect();
    let boundary = out.iter().map(|w| w.window.closes).max();
    let running = old
        .iter()
        .find(|w| w.phase == WindowPhase::Open && w.window.opens <= now);
    let mut covers_now = false;
    for mut w in fresh.into_iter().filter(|w| w.closes > now) {
        if let Some(b) = boundary {
            w.opens = w.opens.max(b);
            w.last_entry = w.last_entry.max(w.opens);
        }
        covers_now |= w.opens <= now;
        out.push(WindowState {
            window: w,
            phase: WindowPhase::Open,
        });
    }
    if let Some(run) = running
        && !covers_now
    {
        out.push(WindowState {
            window: CustomerWindow {
                opens: run.window.opens,
                last_entry: run.window.last_entry.min(next),
                closes: next,
            },
            phase: WindowPhase::Open,
        });
    }
    out.sort_by_key(|w| (w.window.opens, w.window.closes));
    out
}

/// Baut alle bekannten Tage des Betriebs `account` neu (Personal kam oder
/// ging). Dienstzeiten gelten neu, Fenster nach [`merge_rebuild`].
fn rebuild_business(world: &mut World, account: &AccountId) {
    let now = world.resource::<Clock>().now;
    let days: Vec<u64> = world
        .resource::<Businesses>()
        .by_account
        .get(account)
        .map(|s| s.days.keys().copied().collect())
        .unwrap_or_default();
    for day in days {
        let fresh = plan_business_day(world, account, day);
        let mut businesses = world.resource_mut::<Businesses>();
        let Some(plan) = businesses
            .by_account
            .get_mut(account)
            .and_then(|s| s.days.get_mut(&day))
        else {
            continue;
        };
        let windows = fresh
            .windows
            .into_iter()
            .map(|(place, list)| {
                let old = plan.windows.get(&place).map_or(&[][..], Vec::as_slice);
                let list = list.into_iter().map(|w| w.window).collect();
                (place, merge_rebuild(old, list, now))
            })
            .collect();
        plan.windows = windows;
        plan.duty = fresh.duty;
    }
}

/// Personal hat sich geändert (`spawn_agent_with_role`, `despawn_agent`):
/// Baut jeden Betrieb neu, zu dessen Personal `agent` gehört oder in dessen
/// Dienstplänen er steht. Ohne Betrieb nichts.
pub(crate) fn staff_changed(world: &mut World, agent: AgentId) {
    if world.resource::<BusinessCatalog>().0.is_empty() {
        return;
    }
    let affected: Vec<AccountId> = {
        let catalog = &world.resource::<BusinessCatalog>().0;
        let businesses = world.resource::<Businesses>();
        catalog
            .iter()
            .filter(|(account, spec)| {
                let listed = businesses
                    .by_account
                    .get(*account)
                    .is_some_and(|s| s.days.values().any(|d| d.duty.contains_key(&agent)));
                listed || business_staff(world, spec).iter().any(|&(a, _)| a == agent)
            })
            .map(|(account, _)| account.clone())
            .collect()
    };
    if affected.is_empty() {
        return;
    }
    for account in &affected {
        rebuild_business(world, account);
    }
    let now = world.resource::<Clock>().now;
    refresh_derived(world, now);
}

/// Nimmt die Betriebe des Viertels auf (nach den Konten in
/// `populate_district`) und baut heute, nach dem Bau-Tick auch morgen.
pub(crate) fn add_district(world: &mut World, registry: &Registry, district: &str) {
    let (Some(def), Some(layout)) = (
        registry.district(district),
        registry.district_layout(district),
    ) else {
        return;
    };
    let mut added = Vec::new();
    for unit in def.buildings.iter().flat_map(|b| &b.units) {
        if unit.kind != UnitKind::Shop {
            continue;
        }
        let Some(business) = unit
            .business
            .as_ref()
            .and_then(|id| registry.businesses.get(id))
        else {
            continue;
        };
        let mut places: Vec<PlaceId> = unit
            .rooms
            .iter()
            .filter_map(|r| layout.place_id(&r.id))
            .collect();
        places.sort_unstable();
        let sales = unit
            .rooms
            .iter()
            .filter(|r| r.access == AccessRule::Public)
            .filter_map(|r| Some((layout.place_id(&r.id)?, r.opening_hours.clone()?)))
            .collect();
        let account = AccountId::business(district, &unit.id);
        world.resource_mut::<BusinessCatalog>().0.insert(
            account.clone(),
            BusinessSpec {
                def: business.clone(),
                unit: unit.id.clone(),
                places,
                sales,
            },
        );
        added.push(account);
    }
    if added.is_empty() {
        return;
    }
    let now = world.resource::<Clock>().now;
    for account in &added {
        world
            .resource_mut::<Businesses>()
            .by_account
            .entry(account.clone())
            .or_default();
        build_day(world, account, now.day(), now);
        if now > build_tick(now.day()) {
            build_day(world, account, now.day() + 1, now);
        }
    }
    refresh_derived(world, now);
}

/// Baut [`CustomerHoursView`] und [`BusinessSchedule`] aus [`Businesses`]
/// neu. Nach jeder Änderung an `Businesses` aufrufen: außerhalb des
/// Zeitplans (Bevölkern, Spawn, Wegzug; der Tick `now` läuft noch) mit
/// `from = now`, in [`business_tick`] mit `from = now + 1` (der Tick ist
/// abgearbeitet). So steht in `BusinessSchedule` im vollen Lauf und mit
/// Ereignissprung derselbe Wert.
pub(crate) fn refresh_derived(world: &mut World, from: SimTime) {
    let mut hours = CustomerHours::default();
    {
        let catalog = &world.resource::<BusinessCatalog>().0;
        let businesses = world.resource::<Businesses>();
        for (index, (account, spec)) in catalog.iter().enumerate() {
            let unit = u32::try_from(index).expect("weniger als 2^32 Betriebe");
            for &place in &spec.places {
                hours.unit_of.insert(place, unit);
            }
            for &place in spec.sales.keys() {
                hours.windows.entry(place).or_default();
            }
            let Some(state) = businesses.by_account.get(account) else {
                continue;
            };
            for (&day, plan) in &state.days {
                for (&place, windows) in &plan.windows {
                    hours
                        .windows
                        .entry(place)
                        .or_default()
                        .insert(day, windows.iter().map(|w| w.window).collect());
                }
            }
        }
    }
    let next = world.resource::<Businesses>().next_event_tick(from);
    world.insert_resource(CustomerHoursView(Arc::new(hours)));
    world.insert_resource(BusinessSchedule { next });
}

// ---------------------------------------------------------------------------
// Periodischer Takt
// ---------------------------------------------------------------------------

/// Periodisches System der Betriebe (`SimSet::Periodic`, nach den
/// Wochenzahlungen). Handelt nur an Ticks aus dem eigenen Fahrplan
/// ([`Businesses::next_event_tick`]) und an absoluten Takten, die immer
/// Haltepunkte sind; so sind voller Lauf und Ereignissprung gleich.
///
/// Bisher: Ladenschluss (Fenster `Open` → `Done` bei `closes`; mit dem
/// Ladenschluss-Commit `Closing`) und am letzten Tick des Planfensters der
/// Bau von morgen.
pub fn business_tick(world: &mut World) {
    if world.resource::<BusinessCatalog>().0.is_empty() {
        return;
    }
    let now = world.resource::<Clock>().now;
    let at_build = now == build_tick(now.day());
    let five_minutes = now.is_aligned(SimTime::NEEDS_PERIOD);
    let closing = world
        .resource::<Businesses>()
        .by_account
        .values()
        .flat_map(|s| s.days.values())
        .flat_map(|d| d.windows.values().flatten())
        .any(|w| w.phase == WindowPhase::Closing);
    let due = world
        .resource::<BusinessSchedule>()
        .next
        .is_some_and(|next| now >= next);
    if !(due || at_build || five_minutes || closing) {
        return;
    }
    crate::trace_span!("business_tick");
    let mut changed = false;
    // Ladenschluss je Fenster (Schritt 4 des Entwurfs).
    {
        let mut businesses = world.resource_mut::<Businesses>();
        for state in businesses.by_account.values_mut() {
            let mut closed = 0;
            for w in state
                .days
                .values_mut()
                .flat_map(|d| d.windows.values_mut().flatten())
            {
                if w.phase == WindowPhase::Open && w.window.closes == now {
                    w.phase = WindowPhase::Done;
                    closed += 1;
                }
            }
            state.counters.closings += closed;
            changed |= closed > 0;
        }
    }
    // Bau von morgen (Schritt 9); der Vortag fällt heraus.
    if at_build {
        let accounts: Vec<AccountId> = world
            .resource::<BusinessCatalog>()
            .0
            .keys()
            .cloned()
            .collect();
        let today = now.day();
        for account in &accounts {
            build_day(world, account, today + 1, now);
            if let Some(state) = world
                .resource_mut::<Businesses>()
                .by_account
                .get_mut(account)
            {
                state.days.retain(|&d, _| d >= today);
            }
        }
        changed = true;
    }
    if changed || due {
        refresh_derived(world, now + 1);
    }
}

#[cfg(test)]
mod tests;
