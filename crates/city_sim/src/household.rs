//! Haushalt (Issue #52): Schwellen für Bedingungen mit Balance-Werten und
//! die Haushaltsaufgaben (Entwurf 1.6, 5).
//!
//! Ein Haushalt hat je Spieltag einen Datensatz ([`HouseholdDay`]) mit
//! höchstens einer aktiven Aufgabe ([`Chore`]): Einkauf am Kiosk oder Gang
//! zur Tafel. [`household_tick`] verteilt um 04:00 (Verfügbarkeit im
//! Tagesplan, Rangfolge ohne Zufall), prüft Fristen und legt bei Bedarf im
//! Lauf des Tages offene Aufgaben an. Alles, was er tut, liegt auf dem
//! 5-Minuten-Raster (Fristen werden auf das Raster aufgerundet, Fenster
//! abgerundet), deshalb braucht der Ereignissprung keinen eigenen Termin
//! (Entwurf 11.2).
//!
//! Ohne Task mit `household` in der Registry kehrt [`household_tick`] sofort
//! zurück und legt keine Datensätze an; [`HouseholdChores`] bleibt leer.

use crate::ai::{Personality, PlaceIndex};
use crate::business::{BusinessRules, CustomerHoursView};
use crate::day_plan::{
    BlockHardness, BlockKind, DAY_PLAN_START_TICK_OF_DAY, DayPlan, DayPlans, generate_day_plan,
};
use crate::determinism::StateHasher;
use crate::economy::{AccountId, Ledger};
use crate::execution::{CurrentTask, schedule_wake};
use crate::goods::{CreateReason, GoodsPlan, ItemChange};
use crate::goods::{GoodsCatalog, Item, ItemStatus, Items};
use crate::objects::{ActiveInteraction, ObjectCatalog, ObjectState, ObjectsByPlace, SmartObject};
use crate::player::autopilot::plan_role;
use crate::population::{Household, HouseholdMember, Households};
use crate::scheduler::{AgentIndex, SimLod};
use crate::world::{Clock, WorldSeed};
use bevy_ecs::prelude::*;
use city_content::{
    AccessRule, BindingSource, HouseholdBalance, HouseholdKind, Registry, RoleDef, StepDef,
    TaskDef, taken_good,
};
use city_core::{AgentId, HouseholdId, Money, PlaceId, SimTime};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

/// Warentag der Zutaten, die den Vorrat eines Haushalts bilden (Entwurf 1.1).
pub const INGREDIENT_TAG: &str = "ingredient";

/// Raster aller Zeiten der Haushaltsaufgaben in Minuten (Entwurf 11.2).
const GRID_MINUTES: u16 = 5;
/// Reihenfolge der Arten bei der Wahl (Entwurf 5.4 Schritt 2): erst die
/// Tafel, dann der Kiosk.
const KIND_ORDER: [HouseholdKind; 2] = [HouseholdKind::FoodBank, HouseholdKind::Groceries];
const MINUTES_PER_DAY: u16 = 1440;

// ---------------------------------------------------------------------------
// Abgeleitet aus dem Content (nicht im Hash)
// ---------------------------------------------------------------------------

/// Schwellen für Bedingungen mit Balance-Werten (`FoodBankEligible`). Aus
/// dem Content abgeleitet, nicht im Hash (wie `GoodsRules`).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EligibilityRules {
    /// Tafelberechtigt ist ein Haushalt mit Kasse unter diesem Betrag mal
    /// der Zahl seiner Mitglieder.
    pub food_bank_threshold_per_member: Money,
}

impl EligibilityRules {
    pub fn from_registry(registry: &Registry) -> Self {
        Self {
            food_bank_threshold_per_member: registry
                .balance
                .household
                .food_bank_threshold_per_member,
        }
    }

    /// Ist ein Haushalt mit `members` Mitgliedern und Kasse `balance`
    /// tafelberechtigt? Ohne Haushalt (`balance == None`) oder ohne
    /// Mitglieder nie.
    pub fn food_bank_eligible(&self, balance: Option<Money>, members: u32) -> bool {
        members > 0
            && balance.is_some_and(|b| b < self.food_bank_threshold_per_member.times(members))
    }
}

/// Eine Art von Haushaltsaufgabe, wie der Content sie anlegt: ihr Task, die
/// Planblock-Tags, die Raumtypen ihres Ortes und der Preis einer Portion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChoreKind {
    /// ID des Tasks mit `household: Some(kind)`.
    pub task_id: String,
    /// `allowed_in` des Tasks (Verfügbarkeit im Tagesplan, Entwurf 5.2).
    pub allowed_in: Vec<String>,
    /// Raumtypen aus `BestPlaceOfType` in `bind_at_start`, sortiert.
    pub place_kinds: Vec<String>,
    /// Preis eines Stücks der Ware, die der Task aus einer Auslage nimmt
    /// (`TakeGoods`, `TakeGoodsForPantry`); 0, wenn er nichts kauft.
    pub price: Money,
    /// Die Ware, die der Task aus einer Auslage nimmt; `None`, wenn er
    /// nichts kauft. Für [`HouseholdKind::Groceries`] ist sie auch die Ware
    /// des Startvorrats ([`stock_start_pantry`]).
    pub good: Option<String>,
}

impl ChoreKind {
    fn from_task(registry: &Registry, def: &TaskDef) -> Self {
        let mut place_kinds: Vec<String> = def
            .bind_at_start
            .values()
            .filter_map(|s| match s {
                BindingSource::BestPlaceOfType(kind) => Some(kind.clone()),
                BindingSource::Home
                | BindingSource::AssignedJob
                | BindingSource::FrontOf(_)
                | BindingSource::CarriedGoods(_)
                | BindingSource::StoredGoods(_)
                | BindingSource::DrinkingSpot(_)
                | BindingSource::LeastRecentlyVisitedPlace(_) => None,
            })
            .collect();
        place_kinds.sort();
        place_kinds.dedup();
        let good = bought_good(registry, &def.steps);
        let price = good
            .and_then(|good| registry.goods.get(good))
            .map_or(Money::ZERO, |g| g.price);
        Self {
            task_id: def.id.clone(),
            allowed_in: def.allowed_in.clone(),
            place_kinds,
            price,
            good: good.map(str::to_owned),
        }
    }
}

/// Erste Ware, die ein `Interact` per ID (auch in einer Wahl) aus einer
/// Auslage nimmt.
fn bought_good<'a>(registry: &'a Registry, steps: &'a [StepDef]) -> Option<&'a str> {
    steps.iter().find_map(|step| match step {
        StepDef::Interact { id: Some(id), .. } => registry
            .interactions
            .get(id)
            .and_then(|i| i.effects.iter().find_map(taken_good)),
        _ => bought_good(registry, step.alternatives()?),
    })
}

/// Task „mit Vorrat kochen“ (Entwurf 3.1, 5.12): Kandidat nur mit Vorrat.
pub const FOOD_COOK_TASK: &str = "food.cook";
/// Task, mit dem sich Haushalte ohne Wohnung Essen an der Tafel holen (Notiz 0070).
pub const FETCH_MEALS_TASK: &str = "food_bank.fetch_meals";
/// Task, der eigene Vorratsware aus der Tasche einräumt (Entwurf 5.12).
pub const PANTRY_PUT_AWAY_TASK: &str = "pantry.put_away";
/// Warentag der Ware, die in den Vorrat gehört.
pub const PANTRY_TAG: &str = "pantry";

/// Dringlichkeit des Terms „household“ ohne aktive Aufgabe (`pantry.put_away`)
/// und am Beginn der Rampe (Entwurf 5.8).
pub(crate) fn base_urgency(world: &World) -> f32 {
    world.resource::<ChoreRules>().balance.base_urgency
}

/// Balance-Werte und die Arten der Haushaltsaufgaben aus dem Content.
/// Abgeleitet, nicht im Hash. Ohne Art bleibt [`household_tick`] stumm.
#[derive(Resource, Clone, Debug, Default)]
pub struct ChoreRules {
    pub balance: HouseholdBalance,
    pub kinds: BTreeMap<HouseholdKind, ChoreKind>,
    /// Die Bewertung braucht den Vorrat je Haushalt (eine Haushaltsaufgabe
    /// oder [`FOOD_COOK_TASK`] im Content); sonst bleibt er ungelesen.
    pub tracks_pantry: bool,
}

impl ChoreRules {
    pub fn from_registry(registry: &Registry) -> Self {
        let kinds: BTreeMap<HouseholdKind, ChoreKind> = registry
            .tasks
            .values()
            .filter_map(|def| Some((def.household?, ChoreKind::from_task(registry, def))))
            .collect();
        Self {
            balance: registry.balance.household,
            tracks_pantry: !kinds.is_empty() || registry.tasks.contains_key(FOOD_COOK_TASK),
            kinds,
        }
    }
}

// ---------------------------------------------------------------------------
// Zustand (im Hash)
// ---------------------------------------------------------------------------

/// Herkunft einer Aufgabe. Nur anhängen; Hash-Tag fest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum TaskOrigin {
    /// Verteilung um 04:00.
    Planned,
    /// Bedarf im Lauf des Tages (offen, wer zuerst kommt).
    Spontaneous,
    /// Folgekauf nach einer erledigten Aufgabe mit Teilmenge (Entwurf 5.10).
    FollowUp,
}

impl TaskOrigin {
    pub const fn hash_tag(self) -> u64 {
        match self {
            TaskOrigin::Planned => 0,
            TaskOrigin::Spontaneous => 1,
            TaskOrigin::FollowUp => 2,
        }
    }
}

/// Grund des Verfalls. Nur anhängen; Hash-Tag fest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ExpireReason {
    /// Niemand konnte die Aufgabe bis zur letzten Startzeit beginnen.
    NoOneAvailable,
    /// Der Ort hat heute kein Fenster (mehr).
    ClosedForToday,
    /// Die Kasse reicht nicht für eine Portion.
    CannotAfford,
    /// Der Haushalt ist nicht (mehr) tafelberechtigt.
    NotEligible,
}

impl ExpireReason {
    pub const fn hash_tag(self) -> u64 {
        match self {
            ExpireReason::NoOneAvailable => 0,
            ExpireReason::ClosedForToday => 1,
            ExpireReason::CannotAfford => 2,
            ExpireReason::NotEligible => 3,
        }
    }
}

/// Stand einer Aufgabe. Alle Zeiten liegen auf dem 5-Minuten-Raster, außer
/// `InProgress::since` und `Done::at` (Zeitpunkte von Beginn und Buchung).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChoreStatus {
    /// Offen: jedes Mitglied darf, auch ein ausgeschlossenes (#105, E10);
    /// wer zuerst kommt.
    /// `until` = letzte Startzeit.
    Open { until: SimTime },
    /// Zuständig ist genau `agent`; Frist `deadline` (Beginn bis dahin).
    Assigned {
        agent: AgentId,
        from: SimTime,
        deadline: SimTime,
    },
    /// `agent` hat den Task erfolgreich begonnen (Entwurf 5.7).
    InProgress { agent: AgentId, since: SimTime },
    /// Erledigt (bezahlt bzw. Ware erhalten) durch `agent` um `at`.
    Done { agent: AgentId, at: SimTime },
    /// Verfallen.
    Expired { at: SimTime, reason: ExpireReason },
}

impl ChoreStatus {
    /// Offen, zugewiesen oder in Arbeit.
    pub const fn is_active(&self) -> bool {
        matches!(
            self,
            ChoreStatus::Open { .. }
                | ChoreStatus::Assigned { .. }
                | ChoreStatus::InProgress { .. }
        )
    }

    pub const fn hash_tag(&self) -> u64 {
        match self {
            ChoreStatus::Open { .. } => 0,
            ChoreStatus::Assigned { .. } => 1,
            ChoreStatus::InProgress { .. } => 2,
            ChoreStatus::Done { .. } => 3,
            ChoreStatus::Expired { .. } => 4,
        }
    }

    fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.hash_tag());
        match *self {
            ChoreStatus::Open { until } => h.write_u64(until.ticks()),
            ChoreStatus::Assigned {
                agent,
                from,
                deadline,
            } => {
                h.write_u64(u64::from(agent.raw()));
                h.write_u64(from.ticks());
                h.write_u64(deadline.ticks());
            }
            ChoreStatus::InProgress { agent, since } => {
                h.write_u64(u64::from(agent.raw()));
                h.write_u64(since.ticks());
            }
            ChoreStatus::Done { agent, at } => {
                h.write_u64(u64::from(agent.raw()));
                h.write_u64(at.ticks());
            }
            ChoreStatus::Expired { at, reason } => {
                h.write_u64(at.ticks());
                h.write_u64(reason.hash_tag());
            }
        }
    }
}

/// Eine Haushaltsaufgabe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chore {
    pub kind: HouseholdKind,
    pub origin: TaskOrigin,
    pub status: ChoreStatus,
    /// Angelegt um (Raster); Anfang der Dringlichkeit offener Aufgaben.
    pub since: SimTime,
    /// Zielvorrat in Portionen, beim Anlegen festgelegt (Entwurf 5.3).
    pub target: u32,
    /// Wie oft neu verteilt.
    pub reassigned: u32,
}

impl Chore {
    fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.kind.hash_tag());
        h.write_u64(self.origin.hash_tag());
        h.write_u64(self.since.ticks());
        h.write_u64(u64::from(self.target));
        h.write_u64(u64::from(self.reassigned));
        self.status.hash_into(h);
    }
}

/// Haushaltsaufgaben eines Haushalts an einem Tag.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HouseholdDay {
    pub day: u64,
    /// Aktive oder zuletzt beendete Aufgabe des Tages.
    pub current: Option<Chore>,
    /// Arten, die heute verfallen sind; sie werden heute nicht mehr angelegt.
    pub tried: BTreeSet<HouseholdKind>,
    /// Mitglieder, die heute keine Zuweisung mehr bekommen (Frist verpasst,
    /// abgebrochen). Gilt für alle Arten des Tages, aber nur für die
    /// Neuverteilung: Eine offene Aufgabe dürfen auch sie nehmen (#105, E10).
    pub excluded: BTreeSet<AgentId>,
    /// Heute erledigte Aufgaben (höchstens `household.max_chores_per_day`).
    pub done: u32,
    /// Um 04:00 konnte kein Mitglied zuständig werden; das Ziel deckt dann
    /// `open_extra_days` mehr (Entwurf 5.3).
    pub unreliable: bool,
    /// Deckung des Tages, um 04:00 für die dort betrachtete Art berechnet
    /// (#105, 1A, Entwurf 2.6); `None` ohne Haushaltsart im Content.
    pub cover: Option<DayCover>,
}

/// Deckung eines Tages (#105, 1A, Entwurf 2.2, 2.6): um 04:00 aus der
/// Vorschau auf Fenstertage ([`days_to_window_day`]) berechnet, an jedem Tag.
/// Der spontane Bedarf liest sie für dieselbe Art, statt die Vorschau im
/// 5-Minuten-Takt neu zu rechnen; für eine andere Art (Rückfall Tafel →
/// Kiosk) rechnet er die Menge wie bisher und prüft die Sperre 1A selbst
/// ([`waits_for_window_day`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayCover {
    /// Art, für die die Deckung gilt (gewählte Art, sonst der Kiosk).
    pub kind: HouseholdKind,
    /// Tage Deckung: mit Fenster heute bis zum nächsten Fenstertag (ohne
    /// Fenstertag in 7 Tagen bis zur nächsten Öffnung); ohne Fenster heute
    /// bis zum nächsten Fenstertag, ohne Fenstertag in 7 Tagen bis zur
    /// nächsten Öffnung plus `open_extra_days` (Rückfall wie vor #105).
    pub days: u32,
    /// Davon Tage mit vollem Satz `daily_portions_per_member` (Mengenregel
    /// E12): bei Deckung aus der Vorschau die Tage bis zur nächsten Öffnung,
    /// im Rückfall alle.
    pub full_rate_days: u32,
    /// Heute hat kein Mitglied ein Fenster, aber in den nächsten 7 Tagen
    /// kommt ein Fenstertag: Heute wird keine Aufgabe angelegt, weder um
    /// 04:00 noch spontan (1A).
    pub wait: bool,
}

impl DayCover {
    fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.kind.hash_tag());
        h.write_u64(u64::from(self.days));
        h.write_u64(u64::from(self.full_rate_days));
        h.write_u64(u64::from(self.wait));
    }
}

impl HouseholdDay {
    /// Die aktive Aufgabe (offen, zugewiesen, in Arbeit).
    pub fn active(&self) -> Option<&Chore> {
        self.current.as_ref().filter(|c| c.status.is_active())
    }

    fn active_mut(&mut self) -> Option<&mut Chore> {
        self.current.as_mut().filter(|c| c.status.is_active())
    }

    fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.day);
        h.write_u64(u64::from(self.unreliable));
        h.write_u64(u64::from(self.done));
        h.write_u64(self.tried.len() as u64);
        for kind in &self.tried {
            h.write_u64(kind.hash_tag());
        }
        h.write_u64(self.excluded.len() as u64);
        for agent in &self.excluded {
            h.write_u64(u64::from(agent.raw()));
        }
        match &self.current {
            Some(chore) => {
                h.write_u64(1);
                chore.hash_into(h);
            }
            None => h.write_u64(0),
        }
        match &self.cover {
            Some(cover) => {
                h.write_u64(1);
                cover.hash_into(h);
            }
            None => h.write_u64(0),
        }
    }
}

/// Zähler für den Report, im Hash.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChoreCounters {
    pub assigned: BTreeMap<HouseholdKind, u64>,
    pub opened: BTreeMap<HouseholdKind, u64>,
    pub done: BTreeMap<HouseholdKind, u64>,
    pub reassigned: BTreeMap<HouseholdKind, u64>,
    /// Abschlüsse einer Aufgabe, die schon erledigt war oder für die der
    /// Handelnde nicht zuständig war. Soll 0 sein.
    pub duplicate: BTreeMap<HouseholdKind, u64>,
    pub expired: BTreeMap<(HouseholdKind, ExpireReason), u64>,
    /// Tafel-Portionen je Haushalt; bleibt nach der Auflösung des Haushalts
    /// stehen.
    pub food_bank_portions: BTreeMap<HouseholdId, u64>,
}

impl ChoreCounters {
    fn hash_into(&self, h: &mut StateHasher) {
        for map in [
            &self.assigned,
            &self.opened,
            &self.done,
            &self.reassigned,
            &self.duplicate,
        ] {
            h.write_u64(map.len() as u64);
            for (kind, n) in map {
                h.write_u64(kind.hash_tag());
                h.write_u64(*n);
            }
        }
        h.write_u64(self.expired.len() as u64);
        for ((kind, reason), n) in &self.expired {
            h.write_u64(kind.hash_tag());
            h.write_u64(reason.hash_tag());
            h.write_u64(*n);
        }
        h.write_u64(self.food_bank_portions.len() as u64);
        for (hh, n) in &self.food_bank_portions {
            h.write_u64(u64::from(hh.raw()));
            h.write_u64(*n);
        }
    }
}

/// Alle Haushaltsaufgaben. Je Haushalt höchstens ein Tagesdatensatz, und
/// zwar der des laufenden Tages (bis zur Verteilung um 04:00 der des
/// Vortags). Zustand, geht in den Hash.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HouseholdChores {
    pub days: BTreeMap<HouseholdId, HouseholdDay>,
    pub counters: ChoreCounters,
}

impl HouseholdChores {
    /// Die aktive Aufgabe des Haushalts.
    pub fn active(&self, household: HouseholdId) -> Option<&Chore> {
        self.days.get(&household).and_then(HouseholdDay::active)
    }

    /// Darf `agent` (Mitglied von `household`) den Task der Art `kind` jetzt
    /// wählen? (Entwurf 5.5) Die Zuständige ab `lead_minutes` vor ihrem
    /// Fenster, wer sie begonnen hat, oder bei offener Aufgabe jedes
    /// Mitglied, auch ein ausgeschlossenes (#105, E10: der Ausschluss sperrt
    /// nur die Zuweisung).
    pub fn may_take(
        &self,
        balance: &HouseholdBalance,
        household: HouseholdId,
        kind: HouseholdKind,
        agent: AgentId,
        now: SimTime,
    ) -> bool {
        let Some(day) = self.days.get(&household) else {
            return false;
        };
        let Some(chore) = day.active().filter(|c| c.kind == kind) else {
            return false;
        };
        match chore.status {
            ChoreStatus::Assigned { agent: a, from, .. } => {
                a == agent && now + minutes(balance.lead_minutes) >= from
            }
            ChoreStatus::InProgress { agent: a, .. } => a == agent,
            ChoreStatus::Open { .. } => true,
            ChoreStatus::Done { .. } | ChoreStatus::Expired { .. } => false,
        }
    }

    /// Dringlichkeit der aktiven Aufgabe (Entwurf 5.8): zugewiesen linear von
    /// `base_urgency` bei `from` bis 1,0 an der Frist, offen von
    /// `base_urgency` beim Anlegen bis 1,0 an der letzten Startzeit, in Arbeit
    /// 1,0. `None` ohne aktive Aufgabe.
    pub fn urgency(
        &self,
        balance: &HouseholdBalance,
        household: HouseholdId,
        now: SimTime,
    ) -> Option<f32> {
        let chore = self.active(household)?;
        let base = balance.base_urgency;
        let ramp = |start: SimTime, end: SimTime| {
            if end <= start || now >= end {
                return 1.0;
            }
            if now <= start {
                return base;
            }
            base + (1.0 - base) * ((now - start) as f32 / (end - start) as f32)
        };
        Some(match chore.status {
            ChoreStatus::Assigned { from, deadline, .. } => ramp(from, deadline),
            ChoreStatus::Open { until } => ramp(chore.since, until),
            _ => 1.0,
        })
    }

    /// Schreibt den Zustand in den Hash: je Haushalt (nach `HouseholdId`)
    /// der Tagesdatensatz, danach die Zähler.
    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.days.len() as u64);
        for (hh, day) in &self.days {
            h.write_u64(u64::from(hh.raw()));
            day.hash_into(h);
        }
        self.counters.hash_into(h);
    }

    fn count(map: &mut BTreeMap<HouseholdKind, u64>, kind: HouseholdKind) {
        *map.entry(kind).or_default() += 1;
    }

    /// Lässt die aktive Aufgabe von `household` mit `reason` verfallen; ihre
    /// Art kommt heute nicht wieder.
    fn expire(&mut self, household: HouseholdId, reason: ExpireReason, now: SimTime) {
        let Some(day) = self.days.get_mut(&household) else {
            return;
        };
        let Some(chore) = day.active_mut() else {
            return;
        };
        chore.status = ChoreStatus::Expired { at: now, reason };
        let kind = chore.kind;
        day.tried.insert(kind);
        *self.counters.expired.entry((kind, reason)).or_default() += 1;
    }
}

// ---------------------------------------------------------------------------
// Zeitabschnitte
// ---------------------------------------------------------------------------

/// Zeitabschnitt eines Tages in Minuten seit Mitternacht, `[start, end)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Segment {
    pub start: u16,
    pub end: u16,
}

impl Segment {
    pub const fn new(start: u16, end: u16) -> Self {
        Self { start, end }
    }

    pub const fn len(self) -> u16 {
        self.end.saturating_sub(self.start)
    }

    pub const fn is_empty(self) -> bool {
        self.end <= self.start
    }
}

const fn minutes(m: u16) -> u64 {
    m as u64 * SimTime::TICKS_PER_MINUTE
}

/// Auf das Raster aufrunden.
const fn ceil_grid(m: u16) -> u16 {
    m.div_ceil(GRID_MINUTES) * GRID_MINUTES
}

/// Auf das Raster abrunden.
const fn floor_grid(m: u16) -> u16 {
    m / GRID_MINUTES * GRID_MINUTES
}

/// Zeitpunkt `minute` am Spieltag `day`.
fn at_minute(day: u64, minute: u16) -> SimTime {
    SimTime::from_ticks(day * SimTime::TICKS_PER_DAY + minutes(minute))
}

/// Minute von `t` am Spieltag `day`, aufgerundet bzw. abgerundet, begrenzt
/// auf `0..=1440`.
fn minute_of(t: SimTime, day: u64, round_up: bool) -> u16 {
    let base = day * SimTime::TICKS_PER_DAY;
    let rel = t.ticks().saturating_sub(base);
    let m = if round_up {
        rel.div_ceil(SimTime::TICKS_PER_MINUTE)
    } else {
        rel / SimTime::TICKS_PER_MINUTE
    };
    m.min(u64::from(MINUTES_PER_DAY)) as u16
}

/// Minute des Tages von `now`, auf das Raster aufgerundet.
fn now_minute(now: SimTime) -> u16 {
    ceil_grid(minute_of(now, now.day(), true))
}

/// Raster anwenden (Beginn auf-, Ende abrunden), leere Abschnitte weg,
/// sortieren und Überlappungen zusammenfassen.
fn normalize(segments: impl IntoIterator<Item = Segment>) -> Vec<Segment> {
    let mut segs: Vec<Segment> = segments
        .into_iter()
        .map(|s| Segment::new(ceil_grid(s.start), floor_grid(s.end)))
        .filter(|s| !s.is_empty())
        .collect();
    segs.sort_unstable();
    let mut out: Vec<Segment> = Vec::with_capacity(segs.len());
    for s in segs {
        match out.last_mut() {
            Some(last) if s.start <= last.end => last.end = last.end.max(s.end),
            _ => out.push(s),
        }
    }
    out
}

/// Schnitt zweier sortierter, überlappungsfreier Listen.
fn intersect(a: &[Segment], b: &[Segment]) -> Vec<Segment> {
    let mut out = Vec::new();
    for x in a {
        for y in b {
            let s = Segment::new(x.start.max(y.start), x.end.min(y.end));
            if !s.is_empty() {
                out.push(s);
            }
        }
    }
    normalize(out)
}

/// `a` ohne den Abschnitt `cut`.
fn subtract(a: Vec<Segment>, cut: Segment) -> Vec<Segment> {
    if cut.is_empty() {
        return a;
    }
    let mut out = Vec::with_capacity(a.len() + 1);
    for s in a {
        let left = Segment::new(s.start, s.end.min(cut.start));
        let right = Segment::new(s.start.max(cut.end), s.end);
        out.extend([left, right].into_iter().filter(|p| !p.is_empty()));
    }
    out
}

fn total(segments: &[Segment]) -> u16 {
    segments.iter().map(|s| s.len()).sum()
}

/// Wann ist ein Agent mit Tagesplan `plan` für eine Aufgabe verfügbar
/// (Entwurf 5.2)? Schnitt aus den Planblöcken, deren `allowed_tags` einen
/// Tag aus `allowed_in` enthalten, und den Ortsfenstern `windows`. Nach dem
/// Ende jedes harten Arbeitsblocks zählt erst `after_shift` Minuten später
/// (Heimweg). Auf dem Raster, sortiert, ohne Überlappung.
pub fn availability(
    plan: &DayPlan,
    allowed_in: &[String],
    windows: &[Segment],
    after_shift: u16,
) -> Vec<Segment> {
    let mut segs: Vec<Segment> = plan
        .blocks
        .iter()
        .filter(|b| b.allowed_tags.iter().any(|t| allowed_in.contains(t)))
        .map(|b| Segment::new(b.start_minute, b.end_minute))
        .collect();
    for work in plan
        .blocks
        .iter()
        .filter(|b| b.kind == BlockKind::Work && b.hardness == BlockHardness::Hard)
    {
        let end = work.end_minute;
        segs = subtract(
            segs,
            Segment::new(end, end.saturating_add(after_shift).min(MINUTES_PER_DAY)),
        );
    }
    intersect(&normalize(segs), windows)
}

/// Letzte Startzeit: Ende des letzten Ortsfensters.
pub fn last_start(windows: &[Segment]) -> Option<u16> {
    windows.last().map(|s| s.end)
}

/// Fenster der Orte einer Art an `day`, jeweils bis zur letzten Startzeit
/// (Entwurf 5.2): für Verkaufsräume von Betrieben das Kundenfenster
/// `opens .. last_entry − margin` (Issue #51), sonst die Öffnungszeiten des
/// Raums `open .. close − margin`; ein Raum ohne Öffnungszeiten ist den
/// ganzen Tag offen. Orte sind alle Räume der Raumtypen der Art im Viertel
/// der Wohnung `home`.
pub fn place_windows(world: &World, kind: &ChoreKind, home: PlaceId, day: u64) -> Vec<Segment> {
    let places = world.resource::<PlaceIndex>();
    let hours = &world.resource::<CustomerHoursView>().0;
    let margin = world.resource::<ChoreRules>().balance.start_margin_minutes;
    let weekday = SimTime::at(day, 0, 0).weekday();
    let mut segs = Vec::new();
    for place in places.places_of_kind(home, &kind.place_kinds) {
        if let Some(days) = hours.windows.get(&place) {
            for w in days.get(&day).into_iter().flatten() {
                let end = minute_of(w.last_entry, day, false).saturating_sub(margin);
                segs.push(Segment::new(minute_of(w.opens, day, true), end));
            }
            continue;
        }
        match places.meta(place).and_then(|m| m.opening_hours.as_ref()) {
            None => segs.push(Segment::new(0, MINUTES_PER_DAY.saturating_sub(margin))),
            Some(h) if h.days.is_empty() || h.days.contains(&weekday) => {
                if h.open_minute < h.close_minute {
                    segs.push(Segment::new(
                        h.open_minute,
                        h.close_minute.saturating_sub(margin),
                    ));
                } else {
                    segs.push(Segment::new(h.open_minute, MINUTES_PER_DAY));
                }
            }
            Some(_) => {}
        }
    }
    normalize(segs)
}

/// Ortsfenster einer Art an einem künftigen Tag `day` nur aus den
/// Öffnungszeiten (Vorschau, Entwurf #105, 2.4): Kundenfenster gibt es nur
/// für heute und morgen (Issue #51). Für Verkaufsräume von Betrieben `open ..
/// close − last_entry − margin`, bei normalem Dienst also das Kundenfenster;
/// sonst wie [`place_windows`] `open .. close − margin`, ohne Öffnungszeiten
/// den ganzen Tag.
fn static_place_windows(world: &World, kind: &ChoreKind, home: PlaceId, day: u64) -> Vec<Segment> {
    let places = world.resource::<PlaceIndex>();
    let hours = &world.resource::<CustomerHoursView>().0;
    let margin = world.resource::<ChoreRules>().balance.start_margin_minutes;
    let last_entry = u16::try_from(
        world.resource::<BusinessRules>().last_entry_ticks / SimTime::TICKS_PER_MINUTE,
    )
    .unwrap_or(MINUTES_PER_DAY);
    let weekday = SimTime::at(day, 0, 0).weekday();
    let mut segs = Vec::new();
    for place in places.places_of_kind(home, &kind.place_kinds) {
        let cut = if hours.windows.contains_key(&place) {
            last_entry.saturating_add(margin)
        } else {
            margin
        };
        match places.meta(place).and_then(|m| m.opening_hours.as_ref()) {
            None => segs.push(Segment::new(0, MINUTES_PER_DAY.saturating_sub(cut))),
            Some(h) if h.days.is_empty() || h.days.contains(&weekday) => {
                if h.open_minute < h.close_minute {
                    segs.push(Segment::new(
                        h.open_minute,
                        h.close_minute.saturating_sub(cut),
                    ));
                } else {
                    segs.push(Segment::new(h.open_minute, MINUTES_PER_DAY));
                }
            }
            Some(_) => {}
        }
    }
    normalize(segs)
}

/// Tage bis zum nächsten Fenstertag nach `day` (1..=7) für die Art `kind`
/// (Entwurf #105, 2.2, 2.4): ein Tag, an dem ein Mitglied aus `members` laut
/// erzeugtem Tagesplan (`generate_day_plan`, rein, ohne `AgentRng`)
/// mindestens `min_window_minutes` im passenden Block hat, während der Ort
/// nach seinen Öffnungszeiten offen ist ([`static_place_windows`]). Dieselbe
/// Bedingung wie in [`best_candidate`] um 04:00. `None`: keiner in 7 Tagen.
pub fn days_to_window_day(
    world: &World,
    kind: &ChoreKind,
    home: PlaceId,
    members: &[AgentId],
    day: u64,
) -> Option<u32> {
    first_window_day(world, kind, home, members, day, 1..=7)
}

/// Erster Abstand `d` aus `offsets`, für den `day + d` ein Fenstertag ist
/// (Prädikat wie in [`days_to_window_day`]). Mit `0..=0` prüft der
/// Startvorrat den Starttag selbst (s1).
fn first_window_day(
    world: &World,
    kind: &ChoreKind,
    home: PlaceId,
    members: &[AgentId],
    day: u64,
    offsets: std::ops::RangeInclusive<u32>,
) -> Option<u32> {
    let seed = world.resource::<WorldSeed>().0;
    let index = &world.resource::<AgentIndex>().0;
    let bal = &world.resource::<ChoreRules>().balance;
    let mut ordered = members.to_vec();
    ordered.sort_unstable();
    let role_defs: Vec<(AgentId, &RoleDef)> = ordered
        .into_iter()
        .filter_map(|agent| {
            let entity = *index.get(&agent)?;
            Some((agent, plan_role(world, entity)?))
        })
        .collect();
    offsets.into_iter().find(|&d| {
        let target = day + u64::from(d);
        let windows = static_place_windows(world, kind, home, target);
        !windows.is_empty()
            && role_defs.iter().any(|&(agent, role)| {
                let plan = generate_day_plan(seed, agent, target, role);
                total(&availability(
                    &plan,
                    &kind.allowed_in,
                    &windows,
                    bal.after_shift_minutes,
                )) >= bal.min_window_minutes
            })
    })
}

/// Hat ein Ort der Art an `day` nach seinen Öffnungszeiten offen? Für
/// künftige Tage gibt es noch keine Kundenfenster (Issue #51 baut nur heute
/// und morgen, morgen erst nach 04:00).
fn opens_on(world: &World, kind: &ChoreKind, home: PlaceId, day: u64) -> bool {
    let places = world.resource::<PlaceIndex>();
    let weekday = SimTime::at(day, 0, 0).weekday();
    places
        .places_of_kind(home, &kind.place_kinds)
        .into_iter()
        .any(
            |p| match places.meta(p).and_then(|m| m.opening_hours.as_ref()) {
                None => true,
                Some(h) => h.days.is_empty() || h.days.contains(&weekday),
            },
        )
}

// ---------------------------------------------------------------------------
// Vorrat, Ziel und Bedarf (Entwurf 5.3)
// ---------------------------------------------------------------------------

/// Tage bis zur nächsten Öffnung nach `day` (nach den Öffnungstagen der
/// Orte): Kiosk Mo–Fr 1, Sa 2; Tafel Di 2, Do 2, Sa 3. Höchstens 7.
pub fn cover_days(world: &World, kind: &ChoreKind, home: PlaceId, day: u64) -> u32 {
    (1..=7u32)
        .find(|&d| opens_on(world, kind, home, day + u64::from(d)))
        .unwrap_or(7)
}

/// Auslöser (Mengenregel, Entwurf #105, 2.5): für die ersten
/// `full_rate_days` Tage der Deckung `daily_portions_per_member`, für die
/// übrigen `cover − full_rate_days` Tage `extended_daily_portions_per_member`
/// Portionen je Mitglied und Tag. Mit `full_rate_days >= cover` ist das die
/// Formel aus #52: Portionen je Mitglied und Tag mal Mitglieder mal Deckung.
pub fn trigger(bal: &HouseholdBalance, members: u32, cover: u32, full_rate_days: u32) -> u32 {
    let full = full_rate_days.min(cover);
    bal.daily_portions_per_member
        .saturating_mul(members)
        .saturating_mul(full)
        .saturating_add(
            bal.extended_daily_portions_per_member
                .saturating_mul(members)
                .saturating_mul(cover - full),
        )
}

/// Ziel: Auslöser plus Reserve je Mitglied.
pub fn target(bal: &HouseholdBalance, members: u32, cover: u32, full_rate_days: u32) -> u32 {
    trigger(bal, members, cover, full_rate_days)
        .saturating_add(bal.reserve_per_member.saturating_mul(members))
}

/// Eigene Zutaten eines Haushalts in Portionen: Posten mit Tag
/// [`INGREDIENT_TAG`], Eigentümer Haushaltskasse und Status `Owned`, in
/// Objekten der eigenen Wohnung und in den Taschen der Mitglieder.
pub fn pantry_stock(world: &World, household: HouseholdId) -> u32 {
    let Some(hh) = world.resource::<Households>().0.get(&household) else {
        return 0;
    };
    let owner = AccountId::Household(household);
    let items = world.resource::<Items>();
    let catalog = world.resource::<GoodsCatalog>();
    let own = |item: &Item| {
        item.owner.as_ref() == Some(&owner)
            && item.status == ItemStatus::Owned
            && catalog
                .goods
                .get(&item.good)
                .is_some_and(|g| g.tags.iter().any(|t| t == INGREDIENT_TAG))
    };
    let by_place = &world.resource::<ObjectsByPlace>().0;
    let rooms = (hh.home).map_or_else(Vec::new, |home| {
        world.resource::<PlaceIndex>().places_in_unit(home)
    });
    let in_objects: u32 = rooms
        .iter()
        .filter_map(|p| by_place.get(p))
        .flatten()
        .flat_map(|&(object, _)| items.in_object(object))
        .filter(|(_, item)| own(item))
        .map(|(_, item)| item.qty)
        .fold(0, u32::saturating_add);
    let carried: u32 = hh
        .members
        .iter()
        .flat_map(|&m| items.carried_by(m))
        .filter(|(_, item)| own(item))
        .map(|(_, item)| item.qty)
        .fold(0, u32::saturating_add);
    in_objects.saturating_add(carried)
}

/// Objekt-Tag des Vorratsorts einer Wohnung (Kühlschrank, Entwurf 8.4).
pub const FOOD_STORE_TAG: &str = "food_store";

/// Startvorrat beim Bevölkern (Entwurf 8.4): je Haushalt aus `households`
/// `pantry_per_member` (sonst `start_pantry_per_member` aus der Balance) mal
/// Mitglieder Portionen der Einkaufsware ([`ChoreKind::good`] der Art
/// [`HouseholdKind::Groceries`]) als eigene Ware im Objekt mit Tag
/// [`FOOD_STORE_TAG`] und der kleinsten `ObjectId` der Wohnung,
/// `CreateReason::Initial`, ohne Buchung. Ohne Vorgabe bekommt ein Haushalt
/// ohne Fenster am Starttag mindestens das Ziel bis zum ersten Fenstertag
/// ([`start_pantry_target`], #105 s1). Haushalte in `HouseholdId`-
/// Reihenfolge, ein Batch; aufzurufen nach dem Startbestand der Betriebe,
/// damit die Item-IDs fest liegen. Ohne Einkaufsaufgabe im Content, ohne
/// Kühlschrank oder mit Menge 0 entsteht nichts.
pub(crate) fn stock_start_pantry(world: &mut World, households: &[(HouseholdId, Option<u32>)]) {
    let rules = world.resource::<ChoreRules>();
    let Some(good) = rules
        .kinds
        .get(&HouseholdKind::Groceries)
        .and_then(|k| k.good.clone())
    else {
        return;
    };
    let default = rules.balance.start_pantry_per_member;
    let mut ordered = households.to_vec();
    ordered.sort_unstable_by_key(|&(id, _)| id);
    let mut changes = Vec::new();
    {
        let objects = world.resource::<crate::objects::ObjectCatalog>();
        let by_place = &world.resource::<ObjectsByPlace>().0;
        let places = world.resource::<PlaceIndex>();
        let all = world.resource::<Households>();
        for (id, per_member) in ordered {
            let Some((hh, home)) = all.0.get(&id).and_then(|hh| Some((hh, hh.home?))) else {
                continue;
            };
            let members = u32::try_from(hh.members.len()).unwrap_or(u32::MAX);
            let qty = match per_member {
                Some(n) => n.saturating_mul(members),
                None => default.saturating_mul(members).max(start_pantry_target(
                    world,
                    home,
                    &hh.members,
                )),
            };
            if qty == 0 {
                continue;
            }
            let store = places
                .places_in_unit(home)
                .iter()
                .filter_map(|p| by_place.get(p))
                .flatten()
                .filter(|&&(_, entity)| {
                    world
                        .get::<crate::objects::SmartObject>(entity)
                        .and_then(|o| objects.objects.get(&o.type_id))
                        .is_some_and(|t| t.tags.iter().any(|tag| tag == FOOD_STORE_TAG))
                })
                .map(|&(object, _)| object)
                .min();
            let Some(object) = store else { continue };
            changes.push(ItemChange::Create {
                good: good.clone(),
                qty,
                owner: Some(AccountId::Household(id)),
                status: ItemStatus::Owned,
                at: crate::goods::ItemLocation::InObject { object },
                reason: CreateReason::Initial,
            });
        }
    }
    if changes.is_empty() {
        return;
    }
    let applied = world.resource_mut::<Items>().apply(&changes);
    debug_assert!(applied.is_ok(), "Startvorrat abgelehnt: {applied:?}");
}

/// Startvorrat nach s1 (#105, Entwurf 2.2, 2.5): Hat am Starttag (Tag der
/// Uhr beim Bevölkern) kein Mitglied ein Fenster für den Kiosk, kommt aber
/// in den nächsten 7 Tagen ein Fenstertag, das Ziel mit Deckung bis dorthin
/// und vollem Satz bis zur nächsten Öffnung (`b_flat_6` ab Montag: Deckung
/// 5, davon 1 Tag, also 18). Sonst 0. Fenster nach demselben Prädikat wie
/// die Vorschau (erzeugter Plan, statische Öffnungszeiten).
fn start_pantry_target(world: &World, home: PlaceId, members: &[AgentId]) -> u32 {
    let rules = world.resource::<ChoreRules>();
    let Some(spec) = rules.kinds.get(&HouseholdKind::Groceries) else {
        return 0;
    };
    let day = world.resource::<Clock>().now.day();
    if first_window_day(world, spec, home, members, day, 0..=0).is_some() {
        return 0;
    }
    let Some(cover) = days_to_window_day(world, spec, home, members, day) else {
        return 0;
    };
    let n = u32::try_from(members.len()).unwrap_or(u32::MAX);
    let open = cover_days(world, spec, home, day).min(cover);
    target(&rules.balance, n, cover, open)
}

/// Fehlmenge bis zum Ziel der aktiven Aufgabe; 0 ohne aktive Aufgabe.
/// Füllt `ActorGoods::pantry_need`.
pub fn pantry_need(world: &World, household: HouseholdId) -> u32 {
    let Some(chore) = world.resource::<HouseholdChores>().active(household) else {
        return 0;
    };
    chore.target.saturating_sub(pantry_stock(world, household))
}

/// [`pantry_need`] des Haushalts eines Agenten; 0 ohne Haushalt. Von Hand gesteuert
/// hat der Spieler keine Haushaltsaufgabe und nimmt ein Stück je Wahl (vorläufig,
/// Notiz 0050).
pub(crate) fn pantry_need_of(world: &World, entity: Entity) -> u32 {
    if crate::player::by_hand(world, entity) {
        return 1;
    }
    world
        .get::<crate::population::HouseholdMember>(entity)
        .map_or(0, |m| pantry_need(world, m.0))
}

/// Tag der essfertigen Tafel-Portionen für Haushalte ohne Wohnung (Notiz 0070).
pub const READY_MEAL_TAG: &str = "ready_meal";

/// Hat der Haushalt des Agenten eine Wohnung? `None` ohne Haushalt.
pub(crate) fn housed(world: &World, entity: Entity) -> Option<bool> {
    let household = world.get::<HouseholdMember>(entity)?.0;
    let household = world.resource::<Households>().0.get(&household)?;
    Some(household.home.is_some())
}

/// Essfertige Portionen, die die Mitglieder bei sich tragen.
fn ready_meals(world: &World, household: &Household) -> u32 {
    let owner = AccountId::Household(household.id);
    let items = world.resource::<Items>();
    let catalog = world.resource::<GoodsCatalog>();
    (household.members.iter())
        .flat_map(|&member| items.carried_by(member))
        .filter(|(_, i)| i.owner.as_ref() == Some(&owner) && i.status == ItemStatus::Owned)
        .filter(|(_, i)| catalog.has_tag(&i.good, READY_MEAL_TAG))
        .map(|(_, i)| i.qty)
        .fold(0, u32::saturating_add)
}

/// Was dem Haushalt von `entity` ohne Wohnung an Essen fehlt: bis zur nächsten Ausgabe der
/// Tafel und bis zum Ziel mit Reserve. Beide nach derselben Mengenregel wie der Vorrat.
/// `None` mit Wohnung oder ohne Haushalt.
fn missing_meals(world: &World, entity: Entity) -> Option<(u32, u32)> {
    let household = world.get::<HouseholdMember>(entity)?.0;
    let household = world.resource::<Households>().0.get(&household)?;
    if household.home.is_some() {
        return None;
    }
    // Die Tafel des Viertels, in dem er ist.
    let here = world.get::<crate::ai::Location>(entity)?.place;
    let (rules, members) = food_bank_rules(world, household)?;
    let cover = cover_days(world, rules.1, here, world.resource::<Clock>().now.day());
    let have = ready_meals(world, household);
    Some((
        trigger(rules.0, members, cover, cover).saturating_sub(have),
        target(rules.0, members, cover, cover).saturating_sub(have),
    ))
}

/// Mengenregeln, Art „Tafel“ und Zahl der Mitglieder; `None` ohne Tafel im Content.
fn food_bank_rules<'w>(
    world: &'w World,
    household: &Household,
) -> Option<((&'w HouseholdBalance, &'w ChoreKind), u32)> {
    let rules = world.resource::<ChoreRules>();
    let kind = rules.kinds.get(&HouseholdKind::FoodBank)?;
    let members = u32::try_from(household.members.len()).unwrap_or(u32::MAX);
    Some(((&rules.balance, kind), members))
}

/// Holt sich, wer keine Wohnung hat, jetzt Essen an der Tafel? Ja, sobald es nicht mehr bis
/// zur nächsten Ausgabe reicht.
pub(crate) fn wants_meals(world: &World, agent: AgentId) -> bool {
    let entity = world.resource::<AgentIndex>().0.get(&agent);
    let missing = entity.and_then(|&entity| missing_meals(world, entity));
    missing.is_some_and(|(short, _)| short > 0)
}

/// Portionen, die die Tafel dem Haushalt des Agenten höchstens gibt (`ReceiveGoods`): ohne
/// Wohnung, bis das Essen bis zur nächsten Ausgabe reicht, sonst die Fehlmenge der
/// Haushaltsaufgabe. Der Spieler hat von Hand keine Aufgabe; für ihn gilt das Ziel, das sie
/// hätte (Notiz 0070).
pub(crate) fn food_bank_need_of(world: &World, entity: Entity) -> u32 {
    if let Some((_, missing)) = missing_meals(world, entity) {
        return missing;
    }
    let Some(&HouseholdMember(id)) = world.get::<HouseholdMember>(entity) else {
        return 0;
    };
    if !crate::player::by_hand(world, entity) {
        return pantry_need(world, id);
    }
    let households = &world.resource::<Households>().0;
    let need = households.get(&id).and_then(|household| {
        let ((balance, kind), members) = food_bank_rules(world, household)?;
        let day = world.resource::<Clock>().now.day();
        let cover = cover_days(world, kind, household.home?, day);
        Some(target(balance, members, cover, cover).saturating_sub(pantry_stock(world, id)))
    });
    need.unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Rangfolge (Entwurf 5.4 Schritt 6)
// ---------------------------------------------------------------------------

/// Verfügbarkeit eines Mitglieds für die Verteilung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberAvailability {
    pub agent: AgentId,
    /// Verfügbare Abschnitte heute (Raster, sortiert).
    pub segments: Vec<Segment>,
    /// Die Rolle hat heute eine Schicht.
    pub shift_today: bool,
    /// Gewissenhaftigkeit als ganze Promille.
    pub conscientiousness_milli: i32,
}

impl MemberAvailability {
    /// Das Segment, in dem die Aufgabe liegt: das erste mit mindestens
    /// `min` Minuten, sonst das erste.
    fn slot(&self, min: u16) -> Option<Segment> {
        self.segments
            .iter()
            .copied()
            .find(|s| s.len() >= min)
            .or_else(|| self.segments.first().copied())
    }
}

/// Frist einer Zuständigen mit Fenster ab `from` im Segment bis `seg_end`
/// (Entwurf 5.4 Schritt 7): höchstens bis Segmentende, `from +
/// assignment_window_minutes` und letzte Startzeit minus
/// `reassign_slack_minutes`, mindestens `min(from + min_deadline_minutes,
/// letzte Startzeit)`; auf das Raster aufgerundet.
pub fn deadline_minute(bal: &HouseholdBalance, from: u16, seg_end: u16, last: u16) -> u16 {
    let upper = seg_end
        .min(from.saturating_add(bal.assignment_window_minutes))
        .min(last.saturating_sub(bal.reassign_slack_minutes));
    let lower = from.saturating_add(bal.min_deadline_minutes).min(last);
    ceil_grid(upper.max(lower)).min(MINUTES_PER_DAY)
}

/// Lässt das Fenster ab `from` nach der Frist noch `reassign_slack_minutes`
/// bis zur letzten Startzeit (Kriterium 2)?
fn fits_slack(bal: &HouseholdBalance, from: u16, last: u16) -> bool {
    u32::from(from) + u32::from(bal.min_deadline_minutes) + u32::from(bal.reassign_slack_minutes)
        <= u32::from(last)
}

/// Rangfolge der Kandidaten, lexikografisch und ohne Zufall: (1) Fenster
/// mit Platz für eine Neuverteilung zuerst, (2) heute ohne Schicht zuerst,
/// (3) frühester Beginn des Segments, (4) Gewissenhaftigkeit absteigend,
/// (5) `AgentId` aufsteigend.
pub fn rank_members(
    members: &[MemberAvailability],
    bal: &HouseholdBalance,
    min_window: u16,
    last: u16,
) -> Vec<AgentId> {
    let mut keyed: Vec<_> = members
        .iter()
        .filter_map(|m| {
            let slot = m.slot(min_window)?;
            Some((
                Reverse(fits_slack(bal, slot.start, last)),
                m.shift_today,
                slot.start,
                Reverse(m.conscientiousness_milli),
                m.agent,
            ))
        })
        .collect();
    keyed.sort();
    keyed.into_iter().map(|k| k.4).collect()
}

// ---------------------------------------------------------------------------
// Verteilung und Takt
// ---------------------------------------------------------------------------

/// Was die Verteilung über einen Haushalt lesen muss.
struct HouseholdView {
    home: PlaceId,
    members: Vec<AgentId>,
    balance: Option<Money>,
}

impl HouseholdView {
    /// `None` auch für den Haushalt des Spielers, solange er sich selbst steuert: Er
    /// bekommt dann keine Aufgaben (Projektplan, „Randfälle“ 2; Notizen 0050, 0058). Ohne
    /// Wohnung gibt es auch im Autopilot nichts zu versorgen (Notiz 0070).
    fn of(world: &World, id: HouseholdId) -> Option<Self> {
        let hh = world.resource::<Households>().0.get(&id)?;
        if crate::player::household_by_hand(world, hh) {
            return None;
        }
        Some(Self {
            home: hh.home?,
            members: hh.members.clone(),
            balance: world
                .resource::<Ledger>()
                .balance(&AccountId::Household(id)),
        })
    }

    fn n(&self) -> u32 {
        u32::try_from(self.members.len()).unwrap_or(u32::MAX)
    }
}

/// Kann der Haushalt die Art jetzt erreichen? Tafel: berechtigt; Kiosk:
/// Kasse reicht für eine Portion.
fn reachable(world: &World, kind: HouseholdKind, hh: &HouseholdView) -> Result<(), ExpireReason> {
    match kind {
        HouseholdKind::FoodBank => world
            .resource::<EligibilityRules>()
            .food_bank_eligible(hh.balance, hh.n())
            .then_some(())
            .ok_or(ExpireReason::NotEligible),
        HouseholdKind::Groceries => {
            let price = world
                .resource::<ChoreRules>()
                .kinds
                .get(&kind)
                .map_or(Money::ZERO, |k| k.price);
            // ⌊Kasse / Preis⌋ ≥ 1; ohne Preis genügt eine Kasse.
            hh.balance
                .is_some_and(|b| !price.is_positive() || b >= price)
                .then_some(())
                .ok_or(ExpireReason::CannotAfford)
        }
    }
}

/// Verfügbarkeit der Mitglieder (ohne `excluded`) für die Art an `day`, ab
/// Minute `from_minute`.
fn member_availability(
    world: &World,
    kind: &ChoreKind,
    hh: &HouseholdView,
    windows: &[Segment],
    day: u64,
    from_minute: u16,
    excluded: &BTreeSet<AgentId>,
) -> Vec<MemberAvailability> {
    let index = &world.resource::<AgentIndex>().0;
    let after_shift = world.resource::<ChoreRules>().balance.after_shift_minutes;
    let weekday = SimTime::at(day, 0, 0).weekday();
    let cut = [Segment::new(from_minute, MINUTES_PER_DAY)];
    hh.members
        .iter()
        .filter(|a| !excluded.contains(a))
        .filter_map(|&agent| {
            let entity = *index.get(&agent)?;
            let plan = world.get::<DayPlans>(entity)?.for_day(day)?;
            let segments = intersect(
                &availability(plan, &kind.allowed_in, windows, after_shift),
                &cut,
            );
            let shift_today =
                plan_role(world, entity).is_some_and(|def| def.shift_for(weekday).is_some());
            let c = world
                .get::<Personality>(entity)
                .map_or(0.0, |p| p.conscientiousness);
            Some(MemberAvailability {
                agent,
                segments,
                shift_today,
                conscientiousness_milli: (c * 1000.0).round() as i32,
            })
        })
        .collect()
}

/// Bestes Mitglied mit mindestens `min_window` Minuten Verfügbarkeit, mit
/// Fensterbeginn und Frist. `None` ohne Kandidaten.
fn best_candidate(
    bal: &HouseholdBalance,
    members: &[MemberAvailability],
    min_window: u16,
    last: u16,
) -> Option<(AgentId, u16, u16)> {
    let candidates: Vec<MemberAvailability> = members
        .iter()
        .filter(|m| total(&m.segments) >= min_window)
        .cloned()
        .collect();
    let agent = *rank_members(&candidates, bal, min_window, last).first()?;
    let slot = candidates
        .iter()
        .find(|m| m.agent == agent)
        .and_then(|m| m.slot(min_window))?;
    Some((
        agent,
        slot.start,
        deadline_minute(bal, slot.start, slot.end, last),
    ))
}

/// Takt der Haushaltsaufgaben in `SimSet::Periodic`, nach `business_tick`
/// (Kundenfenster von heute, Kasse nach dem Zahltag): um 04:00 die
/// Verteilung, auf jedem 5-Minuten-Takt Invariante, Fristen, spontaner
/// Bedarf und der Weckruf vor dem Fenster. Sofortige Rückkehr ohne Haushalts-Task im Content oder außerhalb des
/// Rasters.
pub fn household_tick(world: &mut World) {
    if world.resource::<ChoreRules>().kinds.is_empty() {
        return;
    }
    let now = world.resource::<Clock>().now;
    if !now.is_aligned(SimTime::NEEDS_PERIOD) {
        return;
    }
    crate::trace_span!("household_tick");
    if now.tick_of_day() == DAY_PLAN_START_TICK_OF_DAY {
        distribute(world, now);
    }
    check_in_progress(world, now);
    check_deadlines(world, now);
    open_on_demand(world, now);
    wake_before_window(world, now);
}

/// Deckung des Tages `day` für die Art `kind` (#105, 1A, Entwurf 2.2, 2.6):
/// mit Fenster heute (`!unreliable`) bis zum nächsten Fenstertag, mit vollem
/// Satz bis zur nächsten Öffnung; ohne Fenster heute und mit Fenstertag
/// voraus bis dorthin, ohne Aufgabe (`wait`); ohne Fenstertag in 7 Tagen wie
/// vor #105 bis zur nächsten Öffnung, ohne Fenster heute plus
/// `open_extra_days`, alles mit vollem Satz.
fn day_cover(
    world: &World,
    bal: &HouseholdBalance,
    kind: HouseholdKind,
    spec: &ChoreKind,
    hh: &HouseholdView,
    day: u64,
    unreliable: bool,
) -> DayCover {
    let open = cover_days(world, spec, hh.home, day);
    let (days, full_rate_days, wait) = match (
        days_to_window_day(world, spec, hh.home, &hh.members, day),
        unreliable,
    ) {
        // Ein Fenstertag ist ein Öffnungstag, also `d >= open`.
        (Some(d), false) => (d.max(open), open, false),
        (Some(d), true) => (d, open.min(d), true),
        (None, false) => (open, open, false),
        (None, true) => {
            let days = open + bal.open_extra_days;
            (days, days, false)
        }
    };
    DayCover {
        kind,
        days,
        full_rate_days,
        wait,
    }
}

/// Zuständige wie um 04:00 (Entwurf 5.4): bestes Mitglied über den ganzen
/// Tag, ohne Ausschlüsse, mit `min_window_minutes`. `None` ohne Fenster
/// heute oder ohne Kandidaten (dann gilt der Tag als `unreliable`).
fn dawn_candidate(
    world: &World,
    bal: &HouseholdBalance,
    spec: &ChoreKind,
    hh: &HouseholdView,
    windows: &[Segment],
    day: u64,
) -> Option<(AgentId, u16, u16)> {
    let last = last_start(windows)?;
    let members = member_availability(world, spec, hh, windows, day, 0, &BTreeSet::new());
    best_candidate(bal, &members, bal.min_window_minutes, last)
}

/// Sperre 1A für eine andere Art als die um 04:00 betrachtete (Rückfall
/// Tafel → Kiosk oder umgekehrt): Hat heute kein Mitglied ein Fenster für
/// `spec` und kommt in 7 Tagen ein Fenstertag? Dieselbe Prüfung wie in
/// [`day_cover`] (`wait`), rein und ohne `AgentRng`.
fn waits_for_window_day(
    world: &World,
    bal: &HouseholdBalance,
    spec: &ChoreKind,
    hh: &HouseholdView,
    day: u64,
) -> bool {
    let windows = place_windows(world, spec, hh.home, day);
    dawn_candidate(world, bal, spec, hh, &windows, day).is_none()
        && days_to_window_day(world, spec, hh.home, &hh.members, day).is_some()
}

/// Verteilung um 04:00 (Entwurf 5.4) für jeden Haushalt nach `HouseholdId`.
fn distribute(world: &mut World, now: SimTime) {
    let day = now.day();
    let ids: Vec<HouseholdId> = world.resource::<Households>().0.keys().copied().collect();
    let rules = world.resource::<ChoreRules>().clone();
    let bal = rules.balance;
    for id in ids {
        let Some(hh) = HouseholdView::of(world, id) else {
            continue;
        };
        // 1. Alten Datensatz abschließen.
        {
            let mut chores = world.resource_mut::<HouseholdChores>();
            if let Some(old) = chores.days.get(&id).and_then(HouseholdDay::active) {
                debug_assert!(
                    !matches!(old.status, ChoreStatus::InProgress { .. }),
                    "Haushaltsaufgabe in Arbeit um 04:00: {old:?}"
                );
                chores.expire(id, ExpireReason::NoOneAvailable, now);
            }
        }
        // 2. Art wählen.
        let chosen = KIND_ORDER.into_iter().find_map(|kind| {
            let spec = rules.kinds.get(&kind)?;
            let windows = place_windows(world, spec, hh.home, day);
            (!windows.is_empty() && reachable(world, kind, &hh).is_ok())
                .then_some((kind, spec, windows))
        });
        // 3. Kandidaten (ohne Art: für den Kiosk, wegen `unreliable`).
        let probe = chosen
            .as_ref()
            .map(|(k, s, w)| (*k, *s, w.clone()))
            .or_else(|| {
                let spec = rules.kinds.get(&HouseholdKind::Groceries)?;
                Some((
                    HouseholdKind::Groceries,
                    spec,
                    place_windows(world, spec, hh.home, day),
                ))
            });
        let mut best = None;
        let mut unreliable = false;
        if let Some((_, spec, windows)) = &probe {
            best = dawn_candidate(world, &bal, spec, &hh, windows, day);
            unreliable = best.is_none();
        }
        // Deckung des Tages aus der Vorschau (#105, 1A, Entwurf 2.6).
        let cover = probe
            .as_ref()
            .map(|&(kind, spec, _)| day_cover(world, &bal, kind, spec, &hh, day, unreliable));
        let mut record = HouseholdDay {
            day,
            unreliable,
            cover,
            ..HouseholdDay::default()
        };
        // 4. Auslöser, 5.–7. offen oder zugewiesen. Ohne Fenster heute und
        // mit einem Fenstertag voraus keine Aufgabe (1A).
        if let (Some((kind, _, windows)), Some(cover)) = (chosen, cover.filter(|c| !c.wait)) {
            let last = last_start(&windows).expect("nicht leer");
            let (cover, full) = (cover.days, cover.full_rate_days);
            if pantry_stock(world, id) < trigger(&bal, hh.n(), cover, full) {
                let status = match best {
                    Some((agent, from, deadline)) => ChoreStatus::Assigned {
                        agent,
                        from: at_minute(day, from),
                        deadline: at_minute(day, deadline),
                    },
                    None => ChoreStatus::Open {
                        until: at_minute(day, last),
                    },
                };
                record.current = Some(Chore {
                    kind,
                    origin: TaskOrigin::Planned,
                    status,
                    since: now,
                    target: target(&bal, hh.n(), cover, full),
                    reassigned: 0,
                });
            }
        }
        let mut chores = world.resource_mut::<HouseholdChores>();
        if let Some(chore) = &record.current {
            let counter = match chore.status {
                ChoreStatus::Assigned { .. } => &mut chores.counters.assigned,
                _ => &mut chores.counters.opened,
            };
            HouseholdChores::count(counter, chore.kind);
        }
        chores.days.insert(id, record);
        wake_for(world, id, now);
    }
}

/// Fristen (Entwurf 5.7): zugewiesen und Frist erreicht → wie bei der
/// Freigabe zuerst die Erreichbarkeit; nicht mehr erreichbar → verfallen,
/// ohne Ausschluss (Notiz 0027: sonst darf ein Haushalt aus einer Person
/// am selben Tag nicht mehr auf den Kiosk zurückfallen); sonst Zuständige
/// ausgeschlossen, neu verteilt. Offen und letzte Startzeit erreicht →
/// verfallen.
fn check_deadlines(world: &mut World, now: SimTime) {
    let due: Vec<(HouseholdId, ChoreStatus)> = world
        .resource::<HouseholdChores>()
        .days
        .iter()
        .filter_map(|(&id, day)| Some((id, day.active()?.status)))
        .filter(|(_, status)| match *status {
            ChoreStatus::Assigned { deadline, .. } => now >= deadline,
            ChoreStatus::Open { until } => now >= until,
            _ => false,
        })
        .collect();
    for (id, status) in due {
        match status {
            ChoreStatus::Assigned { agent, .. } => {
                if let Some(Err(reason)) = active_reachable(world, id) {
                    world
                        .resource_mut::<HouseholdChores>()
                        .expire(id, reason, now);
                } else {
                    exclude_and_reassign(world, id, agent, now);
                }
            }
            _ => {
                let reason = if today_windows(world, id, now).is_empty() {
                    ExpireReason::ClosedForToday
                } else {
                    ExpireReason::NoOneAvailable
                };
                world
                    .resource_mut::<HouseholdChores>()
                    .expire(id, reason, now);
            }
        }
    }
}

/// Erreichbarkeit der aktiven Aufgabe des Haushalts (`None` ohne Aufgabe
/// oder Haushalt).
fn active_reachable(world: &World, id: HouseholdId) -> Option<Result<(), ExpireReason>> {
    let kind = world.resource::<HouseholdChores>().active(id)?.kind;
    let hh = HouseholdView::of(world, id)?;
    Some(reachable(world, kind, &hh))
}

/// Fenster heute für die aktive Aufgabe des Haushalts (leer ohne).
fn today_windows(world: &World, id: HouseholdId, now: SimTime) -> Vec<Segment> {
    let Some(kind) = world
        .resource::<HouseholdChores>()
        .active(id)
        .map(|c| c.kind)
    else {
        return Vec::new();
    };
    let (Some(spec), Some(hh)) = (
        world.resource::<ChoreRules>().kinds.get(&kind),
        HouseholdView::of(world, id),
    ) else {
        return Vec::new();
    };
    place_windows(world, spec, hh.home, now.day())
}

/// Neuverteilung der aktiven Aufgabe ab `now` (Entwurf 5.7): erst die
/// Erreichbarkeit, dann ein nicht ausgeschlossenes Mitglied mit der halben
/// Mindestlänge; sonst offen bis zur letzten Startzeit, solange noch Zeit
/// bleibt, auch wenn alle Mitglieder ausgeschlossen sind (#105, E10: sonst
/// verfiel der Samstagseinkauf von Einpersonenhaushalten an der ersten
/// verpassten Frist, und in `b_flat_6` blieb nur die arbeitende Verkäuferin
/// „übrig“); sonst verfallen.
pub(crate) fn reassign(world: &mut World, id: HouseholdId, now: SimTime) {
    let Some((kind, excluded)) = world
        .resource::<HouseholdChores>()
        .days
        .get(&id)
        .and_then(|d| Some((d.active()?.kind, d.excluded.clone())))
    else {
        return;
    };
    let Some(hh) = HouseholdView::of(world, id) else {
        return;
    };
    if let Err(reason) = reachable(world, kind, &hh) {
        world
            .resource_mut::<HouseholdChores>()
            .expire(id, reason, now);
        return;
    }
    let rules = world.resource::<ChoreRules>().clone();
    let bal = rules.balance;
    let Some(spec) = rules.kinds.get(&kind) else {
        return;
    };
    let day = now.day();
    let windows = place_windows(world, spec, hh.home, day);
    let Some(last) = last_start(&windows) else {
        world
            .resource_mut::<HouseholdChores>()
            .expire(id, ExpireReason::ClosedForToday, now);
        return;
    };
    let from_minute = now_minute(now);
    let members = member_availability(world, spec, &hh, &windows, day, from_minute, &excluded);
    let best = best_candidate(&bal, &members, bal.min_window_minutes / 2, last);
    let mut chores = world.resource_mut::<HouseholdChores>();
    let Some(chore) = chores.days.get_mut(&id).and_then(HouseholdDay::active_mut) else {
        return;
    };
    match best {
        Some((agent, from, deadline)) => {
            chore.status = ChoreStatus::Assigned {
                agent,
                from: at_minute(day, from),
                deadline: at_minute(day, deadline),
            };
            chore.reassigned += 1;
            HouseholdChores::count(&mut chores.counters.reassigned, kind);
        }
        None if last >= from_minute.saturating_add(bal.min_remaining_minutes) => {
            chore.status = ChoreStatus::Open {
                until: at_minute(day, last),
            };
            HouseholdChores::count(&mut chores.counters.opened, kind);
        }
        None => chores.expire(id, ExpireReason::NoOneAvailable, now),
    }
    wake_for(world, id, now);
}

/// Spontaner Bedarf und Folgekauf (Entwurf 5.10): Haushalte mit heutigem
/// Datensatz ohne aktive Aufgabe bekommen eine offene Aufgabe, wenn der
/// Vorrat unter dem Auslöser liegt.
fn open_on_demand(world: &mut World, now: SimTime) {
    let day = now.day();
    let rules = world.resource::<ChoreRules>().clone();
    let bal = rules.balance;
    let now_min = now_minute(now);
    type Ready = (
        HouseholdId,
        BTreeSet<HouseholdKind>,
        u32,
        bool,
        Option<DayCover>,
    );
    let ready: Vec<Ready> = world
        .resource::<HouseholdChores>()
        .days
        .iter()
        .filter(|(_, d)| d.day == day && d.active().is_none() && d.done < bal.max_chores_per_day)
        .map(|(&id, d)| (id, d.tried.clone(), d.done, d.unreliable, d.cover))
        .collect();
    for (id, tried, done, unreliable, day_cover) in ready {
        let Some(hh) = HouseholdView::of(world, id) else {
            continue;
        };
        let chosen = KIND_ORDER.into_iter().find_map(|kind| {
            if tried.contains(&kind) {
                return None;
            }
            let spec = rules.kinds.get(&kind)?;
            let last = last_start(&place_windows(world, spec, hh.home, day))?;
            (last >= now_min.saturating_add(bal.min_remaining_minutes)
                && reachable(world, kind, &hh).is_ok())
            .then_some((kind, spec, last))
        });
        let Some((kind, spec, last)) = chosen else {
            continue;
        };
        // Deckung aus 04:00 für dieselbe Art (1A: ohne Fenster heute und mit
        // Fenstertag voraus keine spontane Aufgabe); für eine andere Art die
        // Menge wie vor #105, die Sperre 1A aber auch hier (unten).
        let same_kind = day_cover.filter(|c| c.kind == kind);
        let (cover, full) = match same_kind {
            Some(c) if c.wait => continue,
            Some(c) => (c.days, c.full_rate_days),
            None => {
                let cover = cover_days(world, spec, hh.home, day)
                    + if unreliable { bal.open_extra_days } else { 0 };
                (cover, cover)
            }
        };
        if pantry_stock(world, id) >= trigger(&bal, hh.n(), cover, full) {
            continue;
        }
        // Erst nach dem Auslöser, damit die Vorschau selten läuft.
        if same_kind.is_none() && waits_for_window_day(world, &bal, spec, &hh, day) {
            continue;
        }
        let mut chores = world.resource_mut::<HouseholdChores>();
        let Some(record) = chores.days.get_mut(&id) else {
            continue;
        };
        record.current = Some(Chore {
            kind,
            origin: if done > 0 {
                TaskOrigin::FollowUp
            } else {
                TaskOrigin::Spontaneous
            },
            status: ChoreStatus::Open {
                until: at_minute(day, last),
            },
            since: now,
            target: target(&bal, hh.n(), cover, full),
            reassigned: 0,
        });
        HouseholdChores::count(&mut chores.counters.opened, kind);
        wake_for(world, id, now);
    }
}

// ---------------------------------------------------------------------------
// Anspruch, Beginn, Erledigt, Freigabe (Entwurf 5.6, 5.7)
// ---------------------------------------------------------------------------

/// Bewerbung um eine Haushaltsaufgabe in einem Tick (Teil der Auswahl in
/// `ai::decide_actions`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HouseholdClaim {
    pub household: HouseholdId,
    /// Art des gewählten Tasks (für den Beginn).
    pub kind: HouseholdKind,
    /// Ankunft am ersten Ort des Tasks: `now + claim_route_ticks` bzw.
    /// `now + route_ticks`, wenn der erste Schritt keinen Slot reserviert.
    pub arrival: SimTime,
}

/// Rein und sequenziell: Je Haushalt gewinnt das kleinste `(arrival,
/// agent)`, unabhängig von der Reihenfolge der Eingabe.
pub fn resolve_household_claims(
    claims: impl IntoIterator<Item = (AgentId, HouseholdClaim)>,
) -> BTreeMap<HouseholdId, AgentId> {
    let mut best: BTreeMap<HouseholdId, (SimTime, AgentId)> = BTreeMap::new();
    for (agent, claim) in claims {
        let bid = (claim.arrival, agent);
        best.entry(claim.household)
            .and_modify(|b| *b = (*b).min(bid))
            .or_insert(bid);
    }
    best.into_iter()
        .map(|(hh, (_, agent))| (hh, agent))
        .collect()
}

/// Art eines Haushalts-Tasks (`household` der Task-Definition); `None` für
/// andere Tasks und Ein-Schritt-Tasks.
pub(crate) fn task_kind(world: &World, task_id: &str) -> Option<HouseholdKind> {
    crate::tasks::task_spec(world, task_id)?.def.household
}

/// Ist die aktive Aufgabe von `household` die Art `kind` und in Arbeit bei
/// `agent`?
fn in_progress_by(
    chores: &HouseholdChores,
    household: HouseholdId,
    kind: HouseholdKind,
    agent: AgentId,
) -> bool {
    chores.active(household).is_some_and(|c| {
        c.kind == kind && matches!(c.status, ChoreStatus::InProgress { agent: a, .. } if a == agent)
    })
}

/// Beginn (Entwurf 5.7): Der Task der Art hat begonnen (`apply_pick`, nur bei
/// laufendem Ergebnis). Zugewiesen oder offen → in Arbeit; aus offen zählt
/// das als `assigned`.
pub(crate) fn on_task_started(
    world: &mut World,
    agent: AgentId,
    claim: HouseholdClaim,
    now: SimTime,
) {
    let mut chores = world.resource_mut::<HouseholdChores>();
    let HouseholdChores { days, counters } = &mut *chores;
    let Some(chore) = days
        .get_mut(&claim.household)
        .and_then(HouseholdDay::active_mut)
        .filter(|c| c.kind == claim.kind)
    else {
        return;
    };
    match chore.status {
        ChoreStatus::Assigned { agent: a, .. } if a == agent => {}
        ChoreStatus::Open { .. } => HouseholdChores::count(&mut counters.assigned, claim.kind),
        _ => return,
    }
    chore.status = ChoreStatus::InProgress { agent, since: now };
}

/// Erledigt (Entwurf 5.7): aufgerufen in `objects::record_goods` für jede
/// verbuchte Warenänderung. Zählt, wenn der Wurzel-Task des Agenten eine
/// Haushaltsaufgabe ist und tatsächlich gebucht wurde: Kiosk bezahlt, Tafel
/// mit `Create` aus [`CreateReason::FoodBank`]. In Arbeit beim Agenten →
/// erledigt; sonst Zähler `duplicate`.
pub(crate) fn on_settled(world: &mut World, agent: AgentId, entity: Entity, plan: &GoodsPlan) {
    let paid = plan.payment.is_some() && !plan.paid.is_empty();
    let parcels: u32 = plan
        .changes
        .iter()
        .filter_map(|c| match c {
            ItemChange::Create {
                qty,
                reason: CreateReason::FoodBank,
                ..
            } => Some(*qty),
            _ => None,
        })
        .fold(0, u32::saturating_add);
    if !paid && parcels == 0 {
        return;
    }
    let kind = world
        .get::<CurrentTask>(entity)
        .and_then(|t| task_kind(world, &t.task_id));
    // Ohne Aufgabe holen an der Tafel der Spieler von Hand und wer keine Wohnung hat
    // (Notiz 0070): Ausgegeben ist es trotzdem.
    if kind.is_none()
        && parcels > 0
        && let Some(&HouseholdMember(hh)) = world.get::<HouseholdMember>(entity)
    {
        let mut chores = world.resource_mut::<HouseholdChores>();
        let given = chores.counters.food_bank_portions.entry(hh).or_default();
        *given += u64::from(parcels);
    }
    let Some(kind) = kind.filter(|_| !world.resource::<HouseholdChores>().days.is_empty()) else {
        return;
    };
    let booked = match kind {
        HouseholdKind::Groceries => paid,
        HouseholdKind::FoodBank => parcels > 0,
    };
    let Some(&HouseholdMember(hh)) = world.get::<HouseholdMember>(entity) else {
        return;
    };
    if !booked {
        return;
    }
    let now = world.resource::<Clock>().now;
    let mut chores = world.resource_mut::<HouseholdChores>();
    let mine = in_progress_by(&chores, hh, kind, agent);
    let HouseholdChores { days, counters } = &mut *chores;
    let Some(day) = days.get_mut(&hh).filter(|_| mine) else {
        HouseholdChores::count(&mut counters.duplicate, kind);
        return;
    };
    if let Some(chore) = day.current.as_mut() {
        chore.status = ChoreStatus::Done { agent, at: now };
    }
    day.done += 1;
    HouseholdChores::count(&mut counters.done, kind);
    if kind == HouseholdKind::FoodBank {
        *counters.food_bank_portions.entry(hh).or_default() += u64::from(parcels);
    }
}

/// Freigabe (Entwurf 5.7): aufgerufen in `execution::drop_task` gleich nach
/// dem Herausnehmen des Tasks. War die Aufgabe noch in Arbeit beim Agenten
/// (Ende ohne Buchung), verfällt sie, wenn die Art nicht mehr erreichbar
/// ist, sonst wird der Agent ausgeschlossen und neu verteilt. Steuert sich der
/// Spieler inzwischen selbst, verfällt sie.
pub(crate) fn on_task_dropped(
    world: &mut World,
    agent: AgentId,
    entity: Entity,
    task: Option<&CurrentTask>,
) {
    if world.resource::<HouseholdChores>().days.is_empty() {
        return;
    }
    let Some(kind) = task.and_then(|t| task_kind(world, &t.task_id)) else {
        return;
    };
    let Some(&HouseholdMember(hh)) = world.get::<HouseholdMember>(entity) else {
        return;
    };
    let now = world.resource::<Clock>().now;
    release(world, hh, kind, agent, now);
}

/// Gibt eine Aufgabe in Arbeit bei `agent` frei (Freigabe und Invariante).
fn release(
    world: &mut World,
    household: HouseholdId,
    kind: HouseholdKind,
    agent: AgentId,
    now: SimTime,
) {
    if !in_progress_by(world.resource::<HouseholdChores>(), household, kind, agent) {
        return;
    }
    if !world.resource::<Households>().0.contains_key(&household) {
        return;
    }
    // Ohne Sicht steuert sich der Spieler selbst: Niemand kann sie übernehmen.
    let refused = match HouseholdView::of(world, household) {
        Some(hh) => reachable(world, kind, &hh).err(),
        None => Some(ExpireReason::NoOneAvailable),
    };
    if let Some(reason) = refused {
        world
            .resource_mut::<HouseholdChores>()
            .expire(household, reason, now);
        return;
    }
    exclude_and_reassign(world, household, agent, now);
}

/// Der Autopilot schaltet ein (Notiz 0058): Ab jetzt bekommt der Haushalt Aufgaben.
/// Verteilt wird um 04:00. Danach legt ein leerer Datensatz den Tag an, damit der
/// spontane Bedarf nicht bis morgen wartet. Gibt es ihn schon, bleibt gezählt, was
/// heute erledigt ist; gesperrt ist nichts mehr.
pub(crate) fn resume(world: &mut World, household: HouseholdId, now: SimTime) {
    if world.resource::<ChoreRules>().kinds.is_empty() {
        return;
    }
    let today = now.day();
    let mut chores = world.resource_mut::<HouseholdChores>();
    match chores.days.get_mut(&household) {
        Some(day) if day.day == today => {
            day.tried.clear();
            day.excluded.clear();
        }
        _ if now.tick_of_day() >= DAY_PLAN_START_TICK_OF_DAY => {
            let day = HouseholdDay {
                day: today,
                ..HouseholdDay::default()
            };
            chores.days.insert(household, day);
        }
        _ => {}
    }
}

/// Der Autopilot schaltet aus (Notiz 0058): Die aktive Aufgabe verfällt. `keeps_task`:
/// Der laufende Task geht noch weiter. Dann bleibt eine Aufgabe in Arbeit, bis er
/// bucht oder endet ([`on_settled`], [`on_task_dropped`]). Vor dem Abbruch eines
/// Tasks zu rufen, sonst verteilte der sie neu.
pub(crate) fn suspend(world: &mut World, household: HouseholdId, keeps_task: bool, now: SimTime) {
    let mut chores = world.resource_mut::<HouseholdChores>();
    let running = chores
        .active(household)
        .is_some_and(|c| matches!(c.status, ChoreStatus::InProgress { .. }));
    if !(running && keeps_task) {
        chores.expire(household, ExpireReason::NoOneAvailable, now);
    }
}

fn exclude_and_reassign(world: &mut World, household: HouseholdId, agent: AgentId, now: SimTime) {
    if let Some(day) = world
        .resource_mut::<HouseholdChores>()
        .days
        .get_mut(&household)
    {
        day.excluded.insert(agent);
    }
    reassign(world, household, now);
}

/// Wegzug (Entwurf 5.7): aufgerufen in `SimWorld::despawn_agent` nach dem
/// Austragen aus `Households`. Aufgelöster Haushalt → Datensatz weg (Zähler
/// bleiben); sonst eine Aufgabe der Weggezogenen neu verteilen.
pub(crate) fn on_agent_removed(
    world: &mut World,
    agent: AgentId,
    household: HouseholdId,
    dissolved: bool,
    now: SimTime,
) {
    let chores = world.resource::<HouseholdChores>();
    if chores.days.is_empty() {
        return;
    }
    if dissolved {
        world
            .resource_mut::<HouseholdChores>()
            .days
            .remove(&household);
        return;
    }
    let affected = chores.active(household).is_some_and(|c| {
        matches!(
            c.status,
            ChoreStatus::Assigned { agent: a, .. } | ChoreStatus::InProgress { agent: a, .. }
                if a == agent
        )
    });
    if affected {
        exclude_and_reassign(world, household, agent, now);
    }
}

/// Der ganze Haushalt zieht aus (`rent::move_out`): Datensatz weg, die Zähler
/// bleiben. Muss vor dem ersten Abbruch laufen, sonst verteilte jeder Abbruch
/// die Aufgabe an ein Mitglied, das gleich ebenfalls geht.
pub(crate) fn on_household_leaving(world: &mut World, household: HouseholdId) {
    world
        .resource_mut::<HouseholdChores>()
        .days
        .remove(&household);
}

/// Invariante (Entwurf 5.7): In Arbeit heißt, der Agent hat einen Task,
/// dessen Wurzel-Task die Art hat. Verstöße gibt es nicht (`debug_assert!`);
/// im Release werden sie wie ein Abbruch freigegeben.
fn check_in_progress(world: &mut World, now: SimTime) {
    let index = &world.resource::<AgentIndex>().0;
    let stale: Vec<(HouseholdId, HouseholdKind, AgentId)> = world
        .resource::<HouseholdChores>()
        .days
        .iter()
        .filter_map(|(&id, day)| {
            let chore = day.active()?;
            match chore.status {
                ChoreStatus::InProgress { agent, .. } => Some((id, chore.kind, agent)),
                _ => None,
            }
        })
        .filter(|&(_, kind, agent)| {
            index
                .get(&agent)
                .and_then(|&e| world.get::<CurrentTask>(e))
                .and_then(|t| task_kind(world, &t.task_id))
                != Some(kind)
        })
        .collect();
    debug_assert!(stale.is_empty(), "Haushaltsaufgabe ohne Task: {stale:?}");
    for (id, kind, agent) in stale {
        release(world, id, kind, agent, now);
    }
}

/// Wiedervorlage untätiger Zuständiger (#105, E11): Ist `agent` die
/// Zuständige der aktiven Aufgabe ihres Haushalts (zugewiesen, gleich welcher
/// Art) und darf sie sie jetzt nehmen ([`HouseholdChores::may_take`]), wartet
/// sie untätig höchstens `assigned_idle_recheck_minutes` (in Ticks). `None`
/// sonst, auch bei offener Aufgabe (E11 a). Liest nur gehashten Zustand.
pub(crate) fn assigned_idle_recheck_ticks(
    world: &World,
    agent: AgentId,
    entity: Entity,
    now: SimTime,
) -> Option<u64> {
    let household = world.get::<HouseholdMember>(entity)?.0;
    let chores = world.resource::<HouseholdChores>();
    let chore = chores.active(household)?;
    let assigned = matches!(chore.status, ChoreStatus::Assigned { agent: a, .. } if a == agent);
    let balance = &world.resource::<ChoreRules>().balance;
    (assigned && chores.may_take(balance, household, chore.kind, agent, now))
        .then(|| minutes(balance.assigned_idle_recheck_minutes))
}

// ---------------------------------------------------------------------------
// Weckruf (Entwurf 5.11)
// ---------------------------------------------------------------------------

/// Weckt ein untätiges Mitglied (kein Task, keine Interaktion, nicht von Hand
/// gesteuert) spätestens bei `at`; verfrüht nur, verspätet nie.
fn wake_member(world: &mut World, agent: AgentId, at: SimTime) {
    let Some(&entity) = world.resource::<AgentIndex>().0.get(&agent) else {
        return;
    };
    if world.get::<CurrentTask>(entity).is_some()
        || world.get::<ActiveInteraction>(entity).is_some()
        || crate::player::by_hand(world, entity)
    {
        return;
    }
    if world
        .get::<SimLod>(entity)
        .is_some_and(|lod| lod.next_wake > at)
    {
        schedule_wake(world, agent, entity, at);
    }
}

/// Erster Weckzeitpunkt einer Zuständigen: `max(now + 1, from − lead_minutes)`.
fn lead_wake(from: SimTime, now: SimTime, lead_minutes: u16) -> SimTime {
    SimTime(from.ticks().saturating_sub(minutes(lead_minutes))).max(now + 1)
}

/// Weckruf nach dem Zuweisen oder Öffnen der aktiven Aufgabe von
/// `household`: die Zuständige zum Vorlauf ihres Fensters, bei offener
/// Aufgabe alle Mitglieder im Folgetick, auch ausgeschlossene (#105, E10).
fn wake_for(world: &mut World, household: HouseholdId, now: SimTime) {
    let chores = world.resource::<HouseholdChores>();
    let Some(day) = chores.days.get(&household) else {
        return;
    };
    let Some(chore) = day.active() else {
        return;
    };
    let targets: Vec<(AgentId, SimTime)> = match chore.status {
        ChoreStatus::Assigned { agent, from, .. } => {
            let lead = world.resource::<ChoreRules>().balance.lead_minutes;
            vec![(agent, lead_wake(from, now, lead))]
        }
        ChoreStatus::Open { .. } => {
            let mut members = world
                .resource::<Households>()
                .0
                .get(&household)
                .map(|h| h.members.clone())
                .unwrap_or_default();
            members.sort_unstable();
            members.into_iter().map(|m| (m, now + 1)).collect()
        }
        _ => Vec::new(),
    };
    for (agent, at) in targets {
        wake_member(world, agent, at);
    }
}

/// Weckruf vor dem Fenster (Entwurf 5.11): am ersten Rastertick ab `from −
/// lead_minutes` die Zuständige, falls sie dann untätig ist. Um 04:00 schlafen
/// fast alle, der Weckruf beim Zuweisen greift dann nicht.
fn wake_before_window(world: &mut World, now: SimTime) {
    let lead_minutes = world.resource::<ChoreRules>().balance.lead_minutes;
    let due: Vec<AgentId> = world
        .resource::<HouseholdChores>()
        .days
        .values()
        .filter_map(|day| match day.active()?.status {
            ChoreStatus::Assigned { agent, from, .. } => {
                let lead = from.ticks().saturating_sub(minutes(lead_minutes));
                let grid = SimTime::NEEDS_PERIOD;
                (now.ticks() == lead.div_ceil(grid) * grid).then_some(agent)
            }
            _ => None,
        })
        .collect();
    for agent in due {
        wake_member(world, agent, now + 1);
    }
}

// ---------------------------------------------------------------------------
// Notunterkunft (Entwurf 7.1)
// ---------------------------------------------------------------------------

/// Objekt-Flag „kaputt“. #54 setzt und löscht es (Verschleiß, Reparatur);
/// hier wird es nur gelesen.
pub const BROKEN_FLAG: &str = "broken";

/// Ist das Objekt kaputt (Flag [`BROKEN_FLAG`])?
pub fn is_broken(state: &ObjectState) -> bool {
    state.flag(BROKEN_FLAG)
}

/// Bedürfnisse an die eigene Wohnung aus allen
/// [`AccessRule::HomelessOrLacking`]-Regeln der Viertel (`stay` und `pass`),
/// abgeleitet aus dem Content, nicht im Hash. Kein Tag ist im Code fest
/// verdrahtet: Die Bedürfnisse stehen in den Zugangsregeln, die Pflicht-Tags
/// der Wohnungen in `validation.ron`.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct ShelterNeeds {
    /// Tag → je Mitglied (`per_member`; gilt, wenn eine Regel es verlangt).
    pub needs: BTreeMap<String, bool>,
    /// Die Tags aus `needs`, die Pflicht jeder Wohnung sind
    /// (`apartment_required_tags`): Fehlen zählt wie kaputt.
    pub required: BTreeSet<String>,
}

impl ShelterNeeds {
    pub fn from_registry(registry: &Registry) -> Self {
        let mut needs: BTreeMap<String, bool> = BTreeMap::new();
        for def in registry.districts().values() {
            let rooms = def
                .buildings
                .iter()
                .flat_map(|b| &b.units)
                .flat_map(|u| u.rooms.iter().map(|r| &r.access));
            let outdoor = def.outdoor.iter().map(|z| &z.access);
            let abstract_places = def.outside_world.iter().map(|p| &p.access);
            for access in rooms.chain(outdoor).chain(abstract_places) {
                if let AccessRule::HomelessOrLacking { stay, pass } = access {
                    for need in stay.iter().chain(pass.iter()) {
                        *needs.entry(need.tag.clone()).or_default() |= need.per_member;
                    }
                }
            }
        }
        let required = registry
            .validation
            .iter()
            .flat_map(|v| &v.apartment_required_tags)
            .map(|r| r.tag.clone())
            .filter(|tag| needs.contains_key(tag))
            .collect();
        Self { needs, required }
    }
}

/// Tags aus [`ShelterNeeds`], die die Wohnung von `household` gerade nicht
/// erfüllt (Entwurf 7.1). Gezählt werden die Objekte aller Orte der eigenen
/// Einheit; ein Tag ist nicht erfüllt, wenn
/// - je Mitglied verlangt: weniger heile Objekte mit dem Tag als Mitglieder
///   (Fehlen zählt wie kaputt);
/// - sonst bei einem Pflicht-Tag der Wohnungen: kein heiles Objekt;
/// - sonst: Objekte mit dem Tag gibt es, und alle sind kaputt (eine Wohnung
///   ganz ohne Dusche ist gültig und öffnet nichts).
///
/// Leer, wenn kein Viertel `HomelessOrLacking` nutzt oder der Haushalt
/// nicht (mehr) besteht.
pub fn home_lacking(world: &World, household: HouseholdId) -> BTreeSet<String> {
    let shelter = world.resource::<ShelterNeeds>();
    if shelter.needs.is_empty() {
        return BTreeSet::new();
    }
    let households = &world.resource::<Households>().0;
    let Some((hh, home)) = households
        .get(&household)
        .and_then(|hh| Some((hh, hh.home?)))
    else {
        return BTreeSet::new();
    };
    let catalog = world.resource::<ObjectCatalog>();
    let by_place = &world.resource::<ObjectsByPlace>().0;
    // Tag → (heil, alle)
    let mut counts: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for &(_, entity) in world
        .resource::<PlaceIndex>()
        .places_in_unit(home)
        .iter()
        .filter_map(|p| by_place.get(p))
        .flatten()
    {
        let (Some(object), Some(state)) = (
            world.get::<SmartObject>(entity),
            world.get::<ObjectState>(entity),
        ) else {
            continue;
        };
        let Some(def) = catalog.objects.get(&object.type_id) else {
            continue;
        };
        for tag in &def.tags {
            if let Some((tag, _)) = shelter.needs.get_key_value(tag) {
                let c = counts.entry(tag.as_str()).or_default();
                c.1 += 1;
                if !is_broken(state) {
                    c.0 += 1;
                }
            }
        }
    }
    let members = hh.members.len();
    shelter
        .needs
        .iter()
        .filter(|&(tag, &per_member)| {
            let (working, all) = counts.get(tag.as_str()).copied().unwrap_or_default();
            if per_member {
                working < members
            } else if shelter.required.contains(tag) {
                working == 0
            } else {
                all > 0 && working == 0
            }
        })
        .map(|(tag, _)| tag.clone())
        .collect()
}

/// [`home_lacking`] für den Haushalt eines Agenten; leer ohne Haushalt (der
/// Spieler, Wohnungslose: Zugang über `is_homeless`).
pub(crate) fn home_lacking_of(world: &World, entity: Entity) -> BTreeSet<String> {
    if world.resource::<ShelterNeeds>().needs.is_empty() {
        return BTreeSet::new();
    }
    match world.get::<HouseholdMember>(entity) {
        Some(&HouseholdMember(hh)) => home_lacking(world, hh),
        None => BTreeSet::new(),
    }
}

#[cfg(test)]
mod tests;
