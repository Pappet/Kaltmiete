//! Handwerksbetrieb und Aufträge (Issue #54, Entwurf 1.5, 5.2, 6).
//!
//! Der Betrieb ist kein Agent und hat kein Konto: Er ist eine Regel über
//! [`CraftJobs`] und die Agenten mit der Rolle `balance.maintenance.craft.role`
//! je Viertel. Aufträge vergeben die Eigentümer-Regel ([`owner_orders`],
//! `maintenance_tick` Schritt 4) und später der `Order`-Schritt eines Tasks.
//! Wartezeit und Preis sind ganzzahlig und ohne Zufall (6.2); der Preis wird
//! bei der Vergabe festgesetzt (O4). Gezahlt wird beim Abschluss der
//! Reparatur, nach den Effekten (Variante b, O20, [`on_repaired`]).

use crate::day_plan::{BlockHardness, BlockKind, DayPlans};
use crate::determinism::StateHasher;
use crate::economy::{AccountId, BookingPurpose, Bookings, Ledger, Party, post};
use crate::execution::{AbortReason, CurrentTask};
use crate::goods::carry::choose_slot;
use crate::goods::{
    CarryCapacity, CreateReason, GoodsCatalog, HeldGoods, ItemChange, ItemLocation, ItemStatus,
    Items,
};
use crate::maintenance::{
    DefectId, Defects, MaintenanceEventKind, MaintenanceEvents, RequeueCause, UnitIndex, UnitKey,
};
use crate::objects::{ObjectIndex, ObjectState, SmartObject};
use crate::player::estate::{bills, repair};
use crate::player::gig;
use crate::scheduler::AgentIndex;
use bevy_ecs::prelude::*;
use city_content::{Interaction, Registry, RoleDef};
use city_core::rules::Effect;
use city_core::{AgentId, FlowCategory, Money, ObjectId, PlaceId, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Task des Handwerkers für einen Auftrag (`content/tasks.ron`).
pub const CRAFT_JOB_TASK: &str = "craft.job";
/// Tag der Bereitschaft in der Werkstatt (`craft.standby`): Ein laufender
/// Bereitschafts-Task hindert die Zuteilung nicht, und mit zugeteiltem
/// Auftrag fällt sie aus der Wahl (6.3).
pub const STANDBY_TAG: &str = "craft.standby";
/// Tag des Personalessens (`staff.meal`, Notiz 0025).
const STAFF_MEAL_TAG: &str = "staff.meal";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct JobId(pub u32);

/// Wer den Auftrag vergeben hat. Nur anhängen; Hash-Kennung 0/1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobOrigin {
    /// Eigentümer-Regel (5.2).
    OwnerPolicy,
    /// `Order`-Schritt eines Agenten-Tasks; nur dieser Agent kann ihn über
    /// `CancelOrder` stornieren.
    Task(AgentId),
}

/// Zustand eines Auftrags. Nur anhängen; Hash-Kennung 0–2. Erledigte und
/// stornierte Aufträge verlassen [`CraftJobs::active`] (Zähler, Defekt).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobStatus {
    /// In der Schlange, niemandem zugeteilt (0).
    Queued,
    /// Einem Handwerker zugeteilt, Task noch nicht begonnen (1). Läuft ab
    /// (zurück auf `Queued`), wenn sein Arbeitsblock endet, er nicht mehr
    /// Handwerker ist oder die Zeitgrenze erreicht ist (6.3).
    Assigned { agent: AgentId, at: SimTime },
    /// Handwerker-Task `craft.job` läuft seit `since` (2). Ab hier ist die
    /// Anfahrt angefallen. Invariante: `agent` hat einen `CurrentTask` mit
    /// `task_id == "craft.job"` (6.4).
    Underway { agent: AgentId, since: SimTime },
}

impl JobStatus {
    /// Handwerker des Auftrags (Assigned oder Underway).
    pub fn agent(&self) -> Option<AgentId> {
        match *self {
            JobStatus::Queued => None,
            JobStatus::Assigned { agent, .. } | JobStatus::Underway { agent, .. } => Some(agent),
        }
    }

    fn hash_into(&self, h: &mut StateHasher) {
        match *self {
            JobStatus::Queued => h.write_u64(0),
            JobStatus::Assigned { agent, at } => {
                h.write_u64(1);
                h.write_u64(u64::from(agent.raw()));
                h.write_u64(at.ticks());
            }
            JobStatus::Underway { agent, since } => {
                h.write_u64(2);
                h.write_u64(u64::from(agent.raw()));
                h.write_u64(since.ticks());
            }
        }
    }
}

/// Festpreis, bei der Vergabe aus `balance.ron` berechnet (6.2, O4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobPrice {
    pub call_out: Money,
    pub labor: Money,
    pub material: Money,
}

impl JobPrice {
    pub fn total(&self) -> Money {
        self.call_out + self.labor + self.material
    }
}

/// Ein Auftrag an den Handwerksbetrieb (Entwurf 1.5).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub id: JobId,
    /// Viertel des Objekts; der Betrieb arbeitet nur in seinem Viertel.
    pub district: String,
    pub object: ObjectId,
    pub type_id: String,
    pub place: PlaceId,
    /// Einheit des Objekts; ihre Orte gibt der Auftrag frei (1.9).
    pub unit: Option<UnitKey>,
    pub payer: AccountId,
    pub origin: JobOrigin,
    pub defect: Option<DefectId>,
    pub ordered_at: SimTime,
    /// Gemeldeter Beginn; `quoted_start − ordered_at` ist die gemeldete
    /// Wartezeit (6.2).
    pub quoted_start: SimTime,
    pub price: JobPrice,
    pub status: JobStatus,
    /// Gescheiterte Versuche; ab `max_attempts` gibt der Betrieb auf (7.3).
    pub attempts: u8,
}

impl Job {
    fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(u64::from(self.id.0));
        h.write_str(&self.district);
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
        self.payer.hash_into(h);
        match self.origin {
            JobOrigin::OwnerPolicy => h.write_u64(0),
            JobOrigin::Task(agent) => {
                h.write_u64(1);
                h.write_u64(u64::from(agent.raw()));
            }
        }
        match self.defect {
            Some(d) => {
                h.write_u64(1);
                h.write_u64(u64::from(d.0));
            }
            None => h.write_u64(0),
        }
        h.write_u64(self.ordered_at.ticks());
        h.write_u64(self.quoted_start.ticks());
        for m in [self.price.call_out, self.price.labor, self.price.material] {
            h.write_u64(m.cents() as u64);
        }
        self.status.hash_into(h);
        h.write_u64(u64::from(self.attempts));
    }
}

/// Zähler des Betriebs (im Hash). Alle Felder entstehen schon hier, damit
/// spätere Commits den Hash ohne Aufträge nicht ändern.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftCounters {
    pub ordered: u64,
    pub done: u64,
    pub cancelled: u64,
    /// Stornos nach Abfahrt, mit gebuchter Anfahrt.
    pub call_outs: u64,
    /// Abgebrochene Handwerker-Tasks, Auftrag zurück in die Schlange.
    pub requeued: u64,
    /// Davon mit `Unreachable`.
    pub requeued_unreachable: u64,
    /// Zuteilungen, die abgelaufen sind (Blockende, Wegzug, Zeitgrenze).
    pub assign_expired: u64,
    /// Aufgegeben nach `max_attempts` Versuchen (7.3).
    pub gave_up: u64,
    /// Ohne Kosten storniert, weil das Objekt anders heil wurde (6.6) oder
    /// der Zahler nicht mehr existiert (7.3).
    pub stale_cancelled: u64,
    /// Summe der gemeldeten Wartezeiten (Ticks) über alle Vergaben.
    pub quoted_wait_ticks: u64,
    /// Gebuchte Kosten je Zahler (Reparatur und Anfahrt).
    pub cost_by_payer: BTreeMap<AccountId, Money>,
    /// Gescheiterte Buchungen der Reparatur bzw. der Anfahrt (6.6, O20).
    pub unpaid: u64,
    pub call_out_unpaid: u64,
}

impl CraftCounters {
    fn hash_into(&self, h: &mut StateHasher) {
        for v in [
            self.ordered,
            self.done,
            self.cancelled,
            self.call_outs,
            self.requeued,
            self.requeued_unreachable,
            self.assign_expired,
            self.gave_up,
            self.stale_cancelled,
            self.quoted_wait_ticks,
        ] {
            h.write_u64(v);
        }
        h.write_u64(self.cost_by_payer.len() as u64);
        for (payer, cost) in &self.cost_by_payer {
            payer.hash_into(h);
            h.write_u64(cost.cents() as u64);
        }
        h.write_u64(self.unpaid);
        h.write_u64(self.call_out_unpaid);
    }
}

/// Offene Aufträge mit Zählern (Entwurf 1.5, im Hash bis auf die Indizes).
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct CraftJobs {
    /// Offene Aufträge (Queued, Assigned, Underway) nach ID = FIFO.
    pub active: BTreeMap<JobId, Job>,
    pub next_id: u32,
    pub counters: CraftCounters,
    /// Abgeleitet, nicht im Hash: Auftrag je Handwerker (Assigned oder
    /// Underway, höchstens einer).
    pub by_agent: BTreeMap<AgentId, JobId>,
    /// Abgeleitet, nicht im Hash: Auftrag je Objekt (höchstens einer).
    pub by_object: BTreeMap<ObjectId, JobId>,
}

impl CraftJobs {
    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(u64::from(self.next_id));
        h.write_u64(self.active.len() as u64);
        for job in self.active.values() {
            job.hash_into(h);
        }
        self.counters.hash_into(h);
    }

    /// Summe der Festpreise aktiver Aufträge des Zahlers: reserviert für die
    /// Deckung neuer Aufträge (5.2).
    pub fn committed(&self, payer: &AccountId) -> Money {
        self.active
            .values()
            .filter(|j| &j.payer == payer)
            .map(|j| j.price.total())
            .sum()
    }

    /// Aktiver Auftrag am Objekt.
    pub fn for_object(&self, object: ObjectId) -> Option<&Job> {
        self.active.get(self.by_object.get(&object)?)
    }

    /// Die abgeleiteten Indizes aus dem gehashten Zustand neu gebaut
    /// (Prüfung `indexes_match_rebuild`).
    pub fn rebuilt_indexes(&self) -> (BTreeMap<AgentId, JobId>, BTreeMap<ObjectId, JobId>) {
        let by_agent = self
            .active
            .values()
            .filter_map(|j| j.status.agent().map(|a| (a, j.id)))
            .collect();
        let by_object = self.active.values().map(|j| (j.object, j.id)).collect();
        (by_agent, by_object)
    }

    /// Entfernt den Auftrag aus `active` und beiden Indizes.
    fn remove(&mut self, id: JobId) -> Option<Job> {
        let job = self.active.remove(&id)?;
        self.by_object.remove(&job.object);
        if let Some(agent) = job.status.agent()
            && self.by_agent.get(&agent) == Some(&id)
        {
            self.by_agent.remove(&agent);
        }
        Some(job)
    }
}

/// Arbeitszeiten der Rolle ohne Streuung, aus `RoleDef.shifts` (6.1): je
/// Wochentag (Montag = 0) die Fenster `[start_minute, end_minute)`,
/// aufsteigend.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShiftCalendar(pub [Vec<(u16, u16)>; 7]);

/// So viele Tage sucht [`ShiftCalendar::advance`] höchstens voraus.
const ADVANCE_HORIZON_DAYS: u64 = 8 * 7;

impl ShiftCalendar {
    pub fn from_role(role: &RoleDef) -> Self {
        let mut days: [Vec<(u16, u16)>; 7] = Default::default();
        for shift in &role.shifts {
            for day in &shift.days {
                days[*day as usize].push((shift.start_minute, shift.end_minute));
            }
        }
        for windows in &mut days {
            windows.sort_unstable();
        }
        Self(days)
    }

    /// Legt `work_ticks` Arbeitsticks ab `from` auf die Fenster und liefert
    /// den ersten Arbeitstick danach (bei `0` den ersten Arbeitstick ab
    /// `from`); `None` ohne Fenster im Horizont.
    pub fn advance(&self, from: SimTime, work_ticks: u64) -> Option<SimTime> {
        let minute = SimTime::TICKS_PER_MINUTE;
        let mut remaining = work_ticks;
        for day in from.day()..=from.day() + ADVANCE_HORIZON_DAYS {
            let base = day * SimTime::TICKS_PER_DAY;
            let weekday = city_core::Weekday::from_day_index(day) as usize;
            for &(start, end) in &self.0[weekday] {
                let window_end = base + u64::from(end) * minute;
                let begin = (base + u64::from(start) * minute).max(from.ticks());
                if begin >= window_end {
                    continue;
                }
                let available = window_end - begin;
                if remaining < available {
                    return Some(SimTime::from_ticks(begin + remaining));
                }
                remaining -= available;
            }
        }
        None
    }
}

/// Betrieb je Viertel und Preisregeln (Entwurf 6.1), abgeleitet, nicht im
/// Hash. `staff` ändert sich beim Wegzug eines Handwerkers.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct CraftCatalog {
    /// Rolle der Handwerker.
    pub role: String,
    /// Viertel → Handwerker (aufsteigend), aus der Rolle.
    pub staff: BTreeMap<String, Vec<AgentId>>,
    /// Viertel → Ort der Werkstatt (Arbeitsort der Handwerker).
    pub shop: BTreeMap<String, PlaceId>,
    /// Objekttyp → Preisbestandteile (Material aus `goods.ron`).
    pub prices: BTreeMap<String, JobPrice>,
    /// Objekttyp → Arbeitszeit in Ticks.
    pub labor_ticks: BTreeMap<String, u64>,
    pub overhead_ticks: u64,
    pub lead_ticks: u64,
    pub assign_timeout_ticks: u64,
    pub max_attempts: u8,
    /// Hunger, unter dem der Handwerker in der Schicht erst isst
    /// ([`takes_meal_break`]).
    pub meal_break_below: u8,
    /// Auswärtiger Betrieb ([`CraftCatalog::served_from_outside`]): Anfahrt und
    /// Arbeitszeit in Prozent, frühester Beginn nach der Vergabe.
    pub outside_price_percent: u32,
    pub outside_lead_ticks: u64,
    /// Schicht der Rolle ohne Streuung (Wartezeit-Schätzung).
    pub shift: ShiftCalendar,
    /// Ausrüstung je Handwerker, je ein Stück (6.5): die Ersatzteile aus
    /// `repairs` und die Waren mit Tag `toolbox`, nach Waren-ID.
    pub equipment: Vec<String>,
}

impl CraftCatalog {
    /// Regeln aus `balance.maintenance` (Preise, Zeiten, Schicht der Rolle);
    /// Handwerker und Werkstatt kommen je Viertel beim Bevölkern dazu.
    pub fn from_registry(registry: &Registry) -> Self {
        let maintenance = &registry.balance.maintenance;
        let craft = &maintenance.craft;
        let minute = SimTime::TICKS_PER_MINUTE;
        let mut prices = BTreeMap::new();
        let mut labor_ticks = BTreeMap::new();
        for (type_id, repair) in &maintenance.repairs {
            let labor = Money::from_cents(
                craft.labor_per_hour.cents() * i64::from(repair.labor_minutes) / 60,
            );
            let material = registry
                .goods
                .get(&repair.part)
                .map(|g| g.price)
                .unwrap_or_default();
            prices.insert(
                type_id.clone(),
                JobPrice {
                    call_out: craft.call_out_fee,
                    labor,
                    material,
                },
            );
            labor_ticks.insert(type_id.clone(), u64::from(repair.labor_minutes) * minute);
        }
        let mut equipment: Vec<String> = maintenance
            .repairs
            .values()
            .map(|r| r.part.clone())
            .filter(|g| registry.goods.contains_key(g))
            .chain(
                registry
                    .goods
                    .values()
                    .filter(|g| g.tags.iter().any(|t| t == city_content::TOOLBOX_TAG))
                    .map(|g| g.id.clone()),
            )
            .collect();
        equipment.sort();
        equipment.dedup();
        Self {
            equipment,
            role: craft.role.clone(),
            staff: BTreeMap::new(),
            shop: BTreeMap::new(),
            prices,
            labor_ticks,
            overhead_ticks: u64::from(craft.overhead_minutes) * minute,
            lead_ticks: u64::from(craft.lead_minutes) * minute,
            assign_timeout_ticks: u64::from(craft.assign_timeout_minutes) * minute,
            max_attempts: craft.max_attempts,
            meal_break_below: craft.meal_break_below,
            outside_price_percent: craft.outside_price_percent,
            outside_lead_ticks: u64::from(craft.outside_lead_minutes) * minute,
            shift: registry
                .roles
                .get(&craft.role)
                .map(ShiftCalendar::from_role)
                .unwrap_or_default(),
        }
    }

    /// Trägt die Handwerker eines Viertels ein (`(AgentId, Arbeitsort)` der
    /// Bewohner mit der Rolle). Ohne Handwerker hat das Viertel keinen
    /// Betrieb.
    pub(crate) fn add_staff(
        &mut self,
        district: &str,
        staff: impl IntoIterator<Item = (AgentId, Option<PlaceId>)>,
    ) {
        let mut ids: Vec<(AgentId, Option<PlaceId>)> = staff.into_iter().collect();
        if ids.is_empty() {
            return;
        }
        ids.sort_unstable_by_key(|&(id, _)| id);
        if let Some(shop) = ids.iter().find_map(|&(_, w)| w) {
            self.shop.insert(district.to_owned(), shop);
        }
        self.staff.insert(
            district.to_owned(),
            ids.into_iter().map(|(id, _)| id).collect(),
        );
    }

    /// Handwerker des Viertels (leer ohne Betrieb).
    pub fn staff_of(&self, district: &str) -> &[AgentId] {
        self.staff.get(district).map_or(&[], Vec::as_slice)
    }

    /// Arbeitet hier ein auswärtiger Betrieb (Issue #221)? Nur in einem
    /// Viertel, das einen Handwerker hatte und ihn verloren hat. Ein Viertel
    /// ohne Werkstatt hat weiter keinen Betrieb.
    pub fn served_from_outside(&self, district: &str) -> bool {
        self.shop.contains_key(district) && self.staff_of(district).is_empty()
    }
}

/// Angebot für einen neuen Auftrag (6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quote {
    pub start: SimTime,
    /// `start − now`, auf das 5-Minuten-Raster aufgerundet.
    pub wait: u64,
    pub price: JobPrice,
}

/// Gemeldeter Beginn für einen neuen Auftrag des Typs `type_id` im Viertel
/// `district`, jetzt vergeben (6.2): Rückstand aller aktiven Aufträge des
/// Viertels (`Underway` zur Hälfte) geteilt durch die Zahl der Handwerker,
/// ab `now + lead` auf den Schichtkalender gelegt. Der auswärtige Betrieb
/// (Issue #221) kommt teurer und später, aber ohne Rückstand: Er hat mehr
/// Leute. `None` ohne Betrieb im Viertel oder ohne Preis für den Typ.
pub fn quote(world: &World, district: &str, type_id: &str, now: SimTime) -> Option<Quote> {
    let catalog = world.resource::<CraftCatalog>();
    let mut price = *catalog.prices.get(type_id)?;
    let on_grid = |start: SimTime| {
        (start.ticks() - now.ticks()).div_ceil(SimTime::NEEDS_PERIOD) * SimTime::NEEDS_PERIOD
    };
    if catalog.served_from_outside(district) {
        let raised = |m: Money| {
            Money::from_cents(m.cents() * i64::from(catalog.outside_price_percent) / 100)
        };
        price.call_out = raised(price.call_out);
        price.labor = raised(price.labor);
        let start = catalog.shift.advance(now + catalog.outside_lead_ticks, 0)?;
        let wait = on_grid(start);
        return Some(Quote {
            start: now + wait,
            wait,
            price,
        });
    }
    let n = catalog.staff_of(district).len() as u64;
    if n == 0 {
        return None;
    }
    let backlog: u64 = world
        .resource::<CraftJobs>()
        .active
        .values()
        .filter(|j| j.district == district)
        .map(|j| {
            let ticks =
                catalog.labor_ticks.get(&j.type_id).copied().unwrap_or(0) + catalog.overhead_ticks;
            match j.status {
                JobStatus::Underway { .. } => ticks / 2,
                _ => ticks,
            }
        })
        .sum();
    let start = catalog
        .shift
        .advance(now + catalog.lead_ticks, backlog / n)?;
    let wait = on_grid(start);
    Some(Quote {
        start: now + wait,
        wait,
        price,
    })
}

/// Anfrage an [`place_order`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderRequest {
    pub object: ObjectId,
    pub payer: AccountId,
    pub origin: JobOrigin,
    pub defect: Option<DefectId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderError {
    UnknownObject,
    NotBroken,
    AlreadyOrdered,
    NoCraftBusiness,
    NoPrice,
    InsufficientFunds,
    /// Eine Rechnung des Spielers ist überfällig (Notiz 0097).
    Overdue,
}

/// Vergibt einen Auftrag (Eigentümer-Regel oder `Order`-Schritt, 6.3):
/// Objekt kaputt und ohne Auftrag, Betrieb im Viertel, Preis für den Typ,
/// Deckung `Kontostand − reserviert ≥ Festpreis`. Ein offener Defekt am
/// Objekt bekommt den Auftrag.
pub fn place_order(
    world: &mut World,
    req: OrderRequest,
    now: SimTime,
) -> Result<JobId, OrderError> {
    place_order_with(world, req, false, now)
}

/// [`place_order`]; mit `credit` darf der Spieler auch ohne das Geld bestellen
/// (`player::estate::bills`).
pub(crate) fn place_order_with(
    world: &mut World,
    req: OrderRequest,
    credit: bool,
    now: SimTime,
) -> Result<JobId, OrderError> {
    let entity = *world
        .resource::<ObjectIndex>()
        .0
        .get(&req.object)
        .ok_or(OrderError::UnknownObject)?;
    let (type_id, place) = {
        let obj = world
            .get::<SmartObject>(entity)
            .ok_or(OrderError::UnknownObject)?;
        (obj.type_id.clone(), obj.place)
    };
    if !world
        .get::<ObjectState>(entity)
        .is_some_and(crate::household::is_broken)
    {
        return Err(OrderError::NotBroken);
    }
    if world
        .resource::<CraftJobs>()
        .by_object
        .contains_key(&req.object)
        || gig::is_taken(world, req.object)
    {
        return Err(OrderError::AlreadyOrdered);
    }
    let district = world
        .resource::<crate::ai::PlaceIndex>()
        .district_id(place)
        .ok_or(OrderError::NoCraftBusiness)?
        .to_owned();
    let catalog = world.resource::<CraftCatalog>();
    if catalog.staff_of(&district).is_empty() && !catalog.served_from_outside(&district) {
        return Err(OrderError::NoCraftBusiness);
    }
    let quote = quote(world, &district, &type_id, now).ok_or(OrderError::NoPrice)?;
    let balance = world
        .resource::<Ledger>()
        .balance(&req.payer)
        .ok_or(OrderError::InsufficientFunds)?;
    let committed = world.resource::<CraftJobs>().committed(&req.payer);
    let committed = committed + gig::reserved(world, &req.payer);
    let free = balance - committed;
    bills::check(world, &req.payer, (free, quote.price.total()), credit)?;
    let unit = {
        let units = world.resource::<UnitIndex>();
        units.unit_of(place).and_then(|nr| units.key(nr)).cloned()
    };
    let defect = req.defect.or_else(|| {
        world
            .resource::<Defects>()
            .by_object
            .get(&req.object)
            .copied()
    });
    let mut jobs = world.resource_mut::<CraftJobs>();
    let id = JobId(jobs.next_id);
    jobs.next_id += 1;
    jobs.active.insert(
        id,
        Job {
            id,
            district,
            object: req.object,
            type_id,
            place,
            unit,
            payer: req.payer,
            origin: req.origin,
            defect,
            ordered_at: now,
            quoted_start: quote.start,
            price: quote.price,
            status: JobStatus::Queued,
            attempts: 0,
        },
    );
    jobs.by_object.insert(req.object, id);
    jobs.counters.ordered += 1;
    jobs.counters.quoted_wait_ticks += quote.wait;
    if let Some(d) = defect
        && let Some(open) = world.resource_mut::<Defects>().open.get_mut(&d)
    {
        debug_assert!(open.job.is_none(), "zwei Aufträge an einem Defekt");
        open.job = Some(id);
    }
    world.resource_mut::<MaintenanceEvents>().push(
        now,
        MaintenanceEventKind::Ordered {
            job: id,
            defect,
            quoted_start: quote.start,
            price: quote.price.total(),
        },
    );
    Ok(id)
}

/// Schätzung eines `Order`-Schritts für `object` bei Vergabe `now` (Entwurf
/// 7.1, Projektplan: „Schätzung für Order = gemeldete Wartezeit“): Preis und
/// erwartetes Ende der Reparatur, `quoted_start + Arbeitszeit +
/// Aufschlag / 2`. Hat das Objekt schon einen Auftrag, wartet der Task nur
/// (kein Preis). `None` ohne Betrieb im Viertel oder ohne Preis für den Typ.
/// Ob das Objekt jetzt kaputt ist, prüft erst die Ausführung: In der
/// Schätzung kann es bis zum Schritt noch ausfallen.
pub fn order_estimate(world: &World, object: ObjectId, now: SimTime) -> Option<(Money, SimTime)> {
    let catalog = world.resource::<CraftCatalog>();
    let ready = |start: SimTime, type_id: &str| {
        start + catalog.labor_ticks.get(type_id).copied().unwrap_or(0) + catalog.overhead_ticks / 2
    };
    if let Some(job) = world.resource::<CraftJobs>().for_object(object) {
        return Some((Money::ZERO, ready(job.quoted_start.max(now), &job.type_id)));
    }
    let entity = *world.resource::<ObjectIndex>().0.get(&object)?;
    let obj = world.get::<SmartObject>(entity)?;
    let district = world
        .resource::<crate::ai::PlaceIndex>()
        .district_id(obj.place)?;
    let q = quote(world, district, &obj.type_id, now)?;
    Some((q.price.total(), ready(q.start, &obj.type_id)))
}

/// Ist ein `Order`-Schritt für `object` jetzt ausführbar (Entwurf 7.1,
/// `execution::applicable`)? Mit Haushaltskasse und entweder schon
/// beauftragt (dann nur warten) oder kaputt mit Betrieb und Preis. Die
/// Deckung prüft die Ausführung (`InsufficientFunds`).
pub(crate) fn order_applicable(world: &World, agent: Entity, object: ObjectId) -> bool {
    crate::economy::household_account(world, agent).is_some()
        && (world
            .resource::<CraftJobs>()
            .by_object
            .contains_key(&object)
            || (is_broken_object(world, object)
                && order_estimate(world, object, world.resource::<crate::world::Clock>().now)
                    .is_some()))
}

/// Ergebnis von [`cancel_order`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CancelOutcome {
    /// Kein Auftrag dieses Agenten am Objekt (schon erledigt, aufgegeben,
    /// storniert oder von jemand anderem vergeben).
    NotFound,
    /// Storniert; `call_out` ist die gebuchte Anfahrt (nur ab `Underway`).
    Cancelled { call_out: Option<Money> },
}

/// Storniert den Auftrag, den `by` für `object` vergeben hat
/// (`JobOrigin::Task(by)`, Entwurf 7.2): Kompensation `CancelOrder` und
/// Wegzug des Auftraggebers (7.3).
///
/// - `Queued`, `Assigned`: ohne Kosten; ein zugeteilter Handwerker wählt neu.
/// - `Underway`: Anfahrt vom Zahler an den Betrieb (`CallOut`); scheitert
///   die Buchung, gilt der Storno trotzdem (`call_out_unpaid`, `Unpaid`).
///   Der `craft.job` des Handwerkers bricht danach mit `OrderCancelled` ab
///   (nicht bestrafend); der Auftrag ist dann schon entfernt, sodass
///   `note_abort` keinen Versuch zählt.
///
/// Der Defekt behält Meldung und Frist und verliert nur den Auftrag.
pub fn cancel_order(
    world: &mut World,
    by: AgentId,
    object: ObjectId,
    now: SimTime,
) -> CancelOutcome {
    let Some(job) = world
        .resource::<CraftJobs>()
        .for_object(object)
        .filter(|j| j.origin == JobOrigin::Task(by))
        .cloned()
    else {
        return CancelOutcome::NotFound;
    };
    {
        let mut jobs = world.resource_mut::<CraftJobs>();
        jobs.remove(job.id);
        jobs.counters.cancelled += 1;
    }
    if let Some(d) = job.defect
        && let Some(open) = world.resource_mut::<Defects>().open.get_mut(&d)
    {
        open.job = None;
    }
    let mut call_out = None;
    if let JobStatus::Underway { .. } = job.status {
        let amount = job.price.call_out;
        let booked = world.resource_scope(|world, mut ledger: Mut<Ledger>| {
            let mut log = world.resource_mut::<Bookings>();
            post(
                &mut ledger,
                &mut log,
                now,
                Party::Account(job.payer.clone()),
                Party::OutsideWorld(FlowCategory::CraftServices),
                amount,
                BookingPurpose::CallOut { job: job.id },
            )
        });
        if booked.is_ok() {
            let counters = &mut world.resource_mut::<CraftJobs>().into_inner().counters;
            counters.call_outs += 1;
            *counters.cost_by_payer.entry(job.payer.clone()).or_default() += amount;
            call_out = Some(amount);
        } else {
            world.resource_mut::<CraftJobs>().counters.call_out_unpaid += 1;
            world.resource_mut::<MaintenanceEvents>().push(
                now,
                MaintenanceEventKind::Unpaid {
                    job: job.id,
                    call_out: true,
                },
            );
        }
    }
    world.resource_mut::<MaintenanceEvents>().push(
        now,
        MaintenanceEventKind::Cancelled {
            job: job.id,
            call_out: call_out.is_some(),
            stale: false,
        },
    );
    if let JobStatus::Underway { agent, .. } = job.status {
        abort_craft_task(world, agent);
    }
    CancelOutcome::Cancelled { call_out }
}

/// 04:00 am Folgetag: Neuversuch der Eigentümer-Regel (5.2, 7.3). Liegt auf
/// dem Raster.
pub fn next_day_0400(now: SimTime) -> SimTime {
    SimTime::at(now.day() + 1, 4, 0)
}

/// Eigentümer-Regel (Entwurf 5.2, `maintenance_tick` Schritt 4): Für jeden
/// offenen, gemeldeten Defekt mit abgelaufener Frist, ohne Auftrag und ohne
/// ausstehenden Neuversuch vergibt der Eigentümer einen Auftrag. Fehlt Geld
/// oder ein Betrieb, versucht er es um 04:00 am Folgetag wieder.
///
/// Übersprungen werden Defekte, deren Objekt schon einen Auftrag hat (zur
/// Sicherheit; `register_failure` verknüpft beide), und Defekte an Typen
/// ohne Preis: Die repariert kein Betrieb, sie bleiben ohne Neuversuch offen
/// (die Ladeprüfung lässt sie nur über Testhaken entstehen).
pub(crate) fn owner_orders(world: &mut World, now: SimTime) {
    let jobs = world.resource::<CraftJobs>();
    let prices = &world.resource::<CraftCatalog>().prices;
    let due: Vec<(DefectId, ObjectId, AccountId)> = world
        .resource::<Defects>()
        .open
        .values()
        .filter(|d| {
            d.job.is_none()
                && !jobs.by_object.contains_key(&d.object)
                && !gig::is_taken(world, d.object)
                // Der Spieler entscheidet selbst (Notiz 0097), auch bei Fristen von früher.
                && !matches!(d.owner, Some(AccountId::Household(_)))
                && prices.contains_key(&d.type_id)
                && d.retry_at.is_none_or(|t| t <= now)
                && d.report
                    .as_ref()
                    .and_then(|r| r.deadline)
                    .is_some_and(|t| t <= now)
        })
        .filter_map(|d| Some((d.id, d.object, d.owner.clone()?)))
        .collect();
    for (id, object, owner) in due {
        let req = OrderRequest {
            object,
            payer: owner,
            origin: JobOrigin::OwnerPolicy,
            defect: Some(id),
        };
        let err = match place_order(world, req, now) {
            Ok(_) => continue,
            Err(err) => err,
        };
        debug_assert!(
            matches!(
                err,
                OrderError::InsufficientFunds | OrderError::NoCraftBusiness
            ),
            "Eigentümer-Auftrag: {err:?}"
        );
        let retry_at = next_day_0400(now);
        {
            let mut defects = world.resource_mut::<Defects>();
            if let Some(d) = defects.open.get_mut(&id) {
                d.retry_at = Some(retry_at);
            }
            if err == OrderError::InsufficientFunds {
                defects.counters.deferred_for_funds += 1;
            }
        }
        world.resource_mut::<MaintenanceEvents>().push(
            now,
            MaintenanceEventKind::Deferred {
                defect: id,
                retry_at,
            },
        );
    }
}

/// Zieht die Interaktion eine Ausführungsqualität (Entwurf 3.6)? Nur bei
/// `SetCondition { by_quality: true }`.
pub(crate) fn quality_drawn(interaction: &Interaction) -> bool {
    interaction.effects.iter().any(|e| {
        matches!(
            e,
            Effect::SetCondition {
                by_quality: true,
                ..
            }
        )
    })
}

/// Reparaturweg (Entwurf 6.6): Das Objekt ist wieder heil, durch eine
/// Reparatur des Agenten `agent` oder „anders heil“ (`agent == None`).
///
/// 1. Ein aktiver Auftrag am Objekt endet: regulär, wenn er `Underway` beim
///    reparierenden Agenten ist und sein Zahler noch existiert; sonst ohne
///    Kosten storniert (`stale_cancelled`), ein laufender `craft.job` eines
///    anderen bricht mit `OrderCancelled` ab.
/// 2. Regulär: Buchung des Festpreises nach den Effekten (Variante b, O20);
///    scheitert sie, zählt `unpaid`, die Reparatur gilt trotzdem.
/// 3. Der offene Defekt schließt.
/// 4. Regulär: Auftrag entfernt, `done`.
/// 5. Schlangen am Objekt werden geweckt.
/// 6. Nur mit Agent: Ereignis `Repaired` und, in der Wohnung des Spielers, eine
///    Nachricht an ihn. „Anders heil“ gibt es beim Laden, wenn das Objekt fehlt.
pub(crate) fn on_repaired(
    world: &mut World,
    agent: Option<AgentId>,
    object: ObjectId,
    now: SimTime,
) {
    let job = world.resource::<CraftJobs>().for_object(object).cloned();
    let mut job_done = None;
    if let Some(job) = job {
        let payer_exists = world.resource::<Ledger>().get(&job.payer).is_some();
        let regular = payer_exists
            && matches!(job.status, JobStatus::Underway { agent: a, .. } if Some(a) == agent);
        if regular {
            settle_repair(world, &job, now);
            world.resource_mut::<CraftJobs>().remove(job.id);
            world.resource_mut::<CraftJobs>().counters.done += 1;
            job_done = Some(job.id);
        } else {
            cancel_stale(world, job.id, now);
        }
    }
    let closed = crate::maintenance::close_defect(world, object, now);
    if let Some(defect) = closed {
        gig::defect_closed(world, defect);
        repair::defect_closed(world, defect);
    }
    crate::queues::touch_object(world, object);
    if let Some(agent) = agent {
        let condition = world
            .resource::<ObjectIndex>()
            .0
            .get(&object)
            .and_then(|&e| world.get::<ObjectState>(e))
            .map_or(0, ObjectState::condition);
        world.resource_mut::<MaintenanceEvents>().push(
            now,
            MaintenanceEventKind::Repaired {
                job: job_done,
                object,
                agent,
                condition,
            },
        );
        if let Some(defect) = closed {
            crate::player::mailbox::note_repair(world, defect, Some(agent), now);
        }
    }
}

/// `maintenance_tick` Schritt 6 (Issue #221): Der auswärtige Betrieb erledigt
/// Aufträge in Vierteln ohne eigenen Handwerker. Er ist kein Agent und bleibt
/// unsichtbar. Der Auftrag wartet bis zum gemeldeten Beginn in der Schlange,
/// nach der Arbeitszeit ist das Objekt heil und der Festpreis gebucht. Den
/// Zustand danach setzt die Mitte des Bereichs der Reparatur, ohne Zufall.
pub(crate) fn outside_repairs(world: &mut World, now: SimTime) {
    let catalog = world.resource::<CraftCatalog>();
    let due: Vec<JobId> = world
        .resource::<CraftJobs>()
        .active
        .values()
        .filter(|j| j.status == JobStatus::Queued && catalog.served_from_outside(&j.district))
        .filter(|j| {
            let labor = catalog.labor_ticks.get(&j.type_id).copied().unwrap_or(0);
            j.quoted_start + labor <= now
        })
        .map(|j| j.id)
        .collect();
    for id in due {
        let Some(job) = world.resource::<CraftJobs>().active.get(&id).cloned() else {
            continue;
        };
        // Macht der Spieler es schon, tritt der Betrieb ohne Kosten zurück. Die
        // Annahme zieht den Auftrag zurück, das hier sichert nur ab.
        if gig::is_taken(world, job.object) {
            cancel_stale(world, id, now);
            continue;
        }
        let Some(condition) = crate::objects::repair_from_outside(world, job.object) else {
            debug_assert!(false, "`{}` ohne Reparatur im Content", job.type_id);
            continue;
        };
        settle_repair(world, &job, now);
        let mut jobs = world.resource_mut::<CraftJobs>();
        jobs.remove(id);
        jobs.counters.done += 1;
        let closed = crate::maintenance::close_defect(world, job.object, now);
        if let Some(defect) = closed {
            gig::defect_closed(world, defect);
            repair::defect_closed(world, defect);
        }
        crate::queues::touch_object(world, job.object);
        world.resource_mut::<MaintenanceEvents>().push(
            now,
            MaintenanceEventKind::RepairedFromOutside {
                job: id,
                object: job.object,
                condition,
            },
        );
        if let Some(defect) = closed {
            crate::player::mailbox::note_repair(world, defect, None, now);
        }
    }
}

/// Bucht den Festpreis vom Zahler an den Betrieb in der Außenwelt (6.6,
/// Schritt 2). Bei einem Eigentümerkonto ist ein Scheitern ein Fehler: Die
/// Deckung ist bei der Vergabe geprüft und reserviert (O20).
fn settle_repair(world: &mut World, job: &Job, now: SimTime) {
    let total = job.price.total();
    if bills::issue(world, job, now) {
        let counters = &mut world.resource_mut::<CraftJobs>().into_inner().counters;
        *counters.cost_by_payer.entry(job.payer.clone()).or_default() += total;
        return;
    }
    let booked = world.resource_scope(|world, mut ledger: Mut<Ledger>| {
        let mut log = world.resource_mut::<Bookings>();
        post(
            &mut ledger,
            &mut log,
            now,
            Party::Account(job.payer.clone()),
            Party::OutsideWorld(FlowCategory::CraftServices),
            total,
            BookingPurpose::Repair {
                job: job.id,
                object: job.object,
            },
        )
    });
    match booked {
        Ok(()) => {
            *world
                .resource_mut::<CraftJobs>()
                .counters
                .cost_by_payer
                .entry(job.payer.clone())
                .or_default() += total;
        }
        Err(err) => {
            debug_assert!(
                !matches!(job.payer, AccountId::Owner(_)),
                "Reparatur vom Eigentümerkonto abgelehnt: {err}"
            );
            world.resource_mut::<CraftJobs>().counters.unpaid += 1;
            world.resource_mut::<MaintenanceEvents>().push(
                now,
                MaintenanceEventKind::Unpaid {
                    job: job.id,
                    call_out: false,
                },
            );
        }
    }
}

/// Storniert einen Auftrag ohne Kosten (Objekt anders heil oder Zahler weg,
/// 6.6, 7.3): Auftrag weg, Defekt ohne Auftrag; ein laufender `craft.job`
/// des Handwerkers bricht mit `OrderCancelled` ab.
fn cancel_stale(world: &mut World, id: JobId, now: SimTime) {
    let Some(job) = world.resource_mut::<CraftJobs>().remove(id) else {
        return;
    };
    world.resource_mut::<CraftJobs>().counters.stale_cancelled += 1;
    if let Some(d) = job.defect
        && let Some(open) = world.resource_mut::<Defects>().open.get_mut(&d)
    {
        open.job = None;
    }
    world.resource_mut::<MaintenanceEvents>().push(
        now,
        MaintenanceEventKind::Cancelled {
            job: id,
            call_out: false,
            stale: true,
        },
    );
    if let JobStatus::Underway { agent, .. } = job.status {
        abort_craft_task(world, agent);
    }
}

/// Zieht den Auftrag am Objekt zurück, wenn noch kein Handwerker zugeteilt ist: Der Spieler
/// hat die Reparatur als Gelegenheitsjob angenommen. Kostet nichts.
pub(crate) fn withdraw_queued(world: &mut World, object: ObjectId, now: SimTime) {
    let job = world.resource::<CraftJobs>().for_object(object);
    if let Some(id) = job.filter(|j| j.status == JobStatus::Queued).map(|j| j.id) {
        cancel_stale(world, id, now);
    }
}

/// Bricht den laufenden `craft.job` des Agenten ab (Auftrag storniert, nicht
/// bestrafend). Ohne einen solchen Task ein No-op.
fn abort_craft_task(world: &mut World, agent: AgentId) {
    let Some(&entity) = world.resource::<AgentIndex>().0.get(&agent) else {
        return;
    };
    let Some(task) = world
        .get::<CurrentTask>(entity)
        .filter(|t| t.task_id == CRAFT_JOB_TASK)
        .cloned()
    else {
        return;
    };
    crate::execution::abort_task(world, agent, entity, &task, AbortReason::OrderCancelled);
}

// ---------------------------------------------------------------------------
// Zuteilung, Ablauf, Handwerker-Task (Entwurf 6.3–6.5, 7.3)
// ---------------------------------------------------------------------------

/// Objekt des eigenen Auftrags (Assigned oder Underway), beim Spieler das der angenommenen
/// kleinen Reparatur (`player::gig`): Grundlage von
/// `ActorRights::commission` in beiden Bauwegen des Vertrags (1.7) und der
/// Binding-Quelle `AssignedJob`.
pub fn commission_of(world: &World, agent: AgentId) -> Option<ObjectId> {
    let jobs = world.resource::<CraftJobs>();
    if let Some(job) = jobs.by_agent.get(&agent).and_then(|id| jobs.active.get(id)) {
        return Some(job.object);
    }
    gig::repair_object(world, agent).map(|(object, _)| object)
}

/// Sicht der Aktionswahl auf den eigenen Auftrag (6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobView {
    pub object: ObjectId,
    pub place: PlaceId,
    /// Zugeteilt, `craft.job` noch nicht begonnen.
    pub assigned: bool,
}

/// [`JobView`] des Agenten: `Some` bei Assigned oder Underway.
pub fn job_view(world: &World, agent: AgentId) -> Option<JobView> {
    let jobs = world.resource::<CraftJobs>();
    let Some(job) = jobs.by_agent.get(&agent).and_then(|id| jobs.active.get(id)) else {
        return gig::repair_object(world, agent).map(|(object, place)| JobView {
            object,
            place,
            assigned: false,
        });
    };
    Some(JobView {
        object: job.object,
        place: job.place,
        assigned: matches!(job.status, JobStatus::Assigned { .. }),
    })
}

/// Ist `place` eine Werkstatt und die Interaktion mit diesen Tags das
/// Personalessen? Dafür fährt niemand in der Freizeit her: Es steht nur in der
/// Schicht zur Wahl oder für den, der schon dort ist (Notiz 0077).
pub(crate) fn is_workshop_meal(world: &World, place: PlaceId, tags: &[String]) -> bool {
    tags.iter().any(|t| t == STAFF_MEAL_TAG)
        && world
            .resource::<CraftCatalog>()
            .shop
            .values()
            .any(|&shop| shop == place)
}

/// Pause in der Schicht (Notiz 0077): Ein Handwerker mit Hunger unter
/// `meal_break_below` isst in der Werkstatt, bevor er weiterarbeitet. Sonst
/// überginge der gewichtete Wurf das Essen, und der nächste Auftrag dauert
/// Stunden.
pub(crate) fn takes_meal_break(world: &World, role: &str, hunger: f32) -> bool {
    let catalog = world.resource::<CraftCatalog>();
    role == catalog.role && hunger < f32::from(catalog.meal_break_below)
}

/// Orte der Einheit des eigenen Auftrags (Assigned oder Underway), sonst
/// leer (Entwurf 1.9): Sie gehen in `AccessContext::unlocked_places`. Die
/// Freigabe endet mit dem Auftrag (erledigt, storniert, abgelaufen, zurück in
/// der Schlange). Aufsteigend nach `PlaceId`.
pub fn job_places(world: &World, agent: AgentId) -> Vec<PlaceId> {
    let places = world.resource::<crate::ai::PlaceIndex>();
    let unit = |place| places.places_in_unit(place);
    let mut all = commission_place(world, agent).map_or_else(Vec::new, unit);
    // Was er im eigenen Haus selbst repariert, und seine leeren Wohnungen (Notiz 0097).
    let own = repair::own_place(world, agent).map_or_else(Vec::new, unit);
    let empty = repair::empty_flats(world, agent);
    if !own.is_empty() || !empty.is_empty() {
        all.extend(own.into_iter().chain(empty));
        all.sort_unstable();
        all.dedup();
    }
    all
}

/// Ort des Objekts im eigenen Auftrag (Assigned oder Underway), beim Spieler auch der seines
/// Gelegenheitsjobs. Billig ohne Aufträge (Vorabbruch je Schritt, 7.3).
pub(crate) fn commission_place(world: &World, agent: AgentId) -> Option<PlaceId> {
    let jobs = world.resource::<CraftJobs>();
    match jobs.by_agent.get(&agent).and_then(|id| jobs.active.get(id)) {
        Some(job) => Some(job.place),
        None => gig::work_place(world, agent),
    }
}

/// Hat `agent` einen Auftrag (Assigned oder Underway), dessen Objekt an
/// einem Ort liegt, für den `in_unit` gilt (Entwurf 7.3)? Ausnahme in
/// `closed_for_customer` und `unit_customers` [#51]: Ein Handwerker im Laden
/// ist keine Kundschaft. Der Spieler ist es dort, außer er arbeitet gerade an seinem
/// Gelegenheitsjob.
pub(crate) fn has_commission_in(
    world: &World,
    agent: AgentId,
    in_unit: impl Fn(PlaceId) -> bool,
) -> bool {
    let jobs = world.resource::<CraftJobs>();
    let job = jobs.by_agent.get(&agent).and_then(|id| jobs.active.get(id));
    let place = job.map(|job| job.place);
    place
        .or_else(|| gig::working_place(world, agent))
        .is_some_and(in_unit)
}

/// Hat `agent` als Handwerker einen offenen Auftrag in der eigenen Wohnung? Auch
/// einer in der Schlange zählt: Vor der Schicht ist noch keiner zugeteilt.
pub(crate) fn has_job_at_home(world: &World, agent: AgentId, entity: Entity) -> bool {
    let units = world.resource::<UnitIndex>();
    let Some(home) = crate::maintenance::home_unit(world, entity).and_then(|(_, nr)| units.key(nr))
    else {
        return false;
    };
    let catalog = world.resource::<CraftCatalog>();
    let mut jobs = world.resource::<CraftJobs>().active.values();
    jobs.any(|j| j.unit.as_ref() == Some(home) && catalog.staff_of(&j.district).contains(&agent))
}

/// Ende des harten Arbeitsblocks, der jetzt im lebenden Tagesplan des
/// Agenten läuft; `None` außerhalb der Schicht.
fn hard_work_block_end(world: &World, entity: Entity, now: SimTime) -> Option<SimTime> {
    let block = world.get::<DayPlans>(entity)?.block_at(now)?;
    (block.kind == BlockKind::Work && block.hardness == BlockHardness::Hard).then(|| {
        SimTime::from_ticks(
            now.day() * SimTime::TICKS_PER_DAY
                + u64::from(block.end_minute) * SimTime::TICKS_PER_MINUTE,
        )
    })
}

fn is_broken_object(world: &World, object: ObjectId) -> bool {
    world
        .resource::<ObjectIndex>()
        .0
        .get(&object)
        .and_then(|&e| world.get::<ObjectState>(e))
        .is_some_and(crate::household::is_broken)
}

/// Läuft beim Agenten ein anderer Task als die Bereitschaft?
fn busy_with_other_task(world: &World, entity: Entity) -> bool {
    world.get::<CurrentTask>(entity).is_some_and(|t| {
        !world
            .resource::<crate::objects::ObjectCatalog>()
            .interactions
            .get(&t.task_id)
            .is_some_and(|i| i.tags.iter().any(|tag| tag == STANDBY_TAG))
    })
}

/// Auftrag zurück in die Schlange (Ablauf, Abbruch, Wegzug, Invariante).
/// `attempt`: zählt als gescheiterter Versuch; ab `max_attempts` gibt der
/// Betrieb auf.
fn requeue(world: &mut World, id: JobId, cause: RequeueCause, attempt: bool, now: SimTime) {
    let max_attempts = world.resource::<CraftCatalog>().max_attempts;
    let attempts = {
        let mut jobs = world.resource_mut::<CraftJobs>();
        let Some(job) = jobs.active.get_mut(&id) else {
            return;
        };
        let agent = job.status.agent();
        job.status = JobStatus::Queued;
        if attempt {
            job.attempts = job.attempts.saturating_add(1);
        }
        let attempts = job.attempts;
        if let Some(agent) = agent
            && jobs.by_agent.get(&agent) == Some(&id)
        {
            jobs.by_agent.remove(&agent);
        }
        attempts
    };
    world
        .resource_mut::<MaintenanceEvents>()
        .push(now, MaintenanceEventKind::Requeued { job: id, cause });
    if attempt && attempts >= max_attempts {
        give_up(world, id, now);
    }
}

/// Der Betrieb gibt den Auftrag auf (7.3): entfernt ohne Kosten; der Defekt
/// behält Meldung und Frist, die Eigentümer-Regel vergibt um 04:00 am
/// Folgetag neu.
fn give_up(world: &mut World, id: JobId, now: SimTime) {
    let Some(job) = world.resource_mut::<CraftJobs>().remove(id) else {
        return;
    };
    world.resource_mut::<CraftJobs>().counters.gave_up += 1;
    let retry_at = next_day_0400(now);
    if let Some(d) = job.defect
        && let Some(open) = world.resource_mut::<Defects>().open.get_mut(&d)
    {
        open.job = None;
        open.retry_at = Some(retry_at);
    }
    world.resource_mut::<MaintenanceEvents>().push(
        now,
        MaintenanceEventKind::GaveUp {
            job: id,
            attempts: job.attempts,
        },
    );
}

/// `maintenance_tick` Schritt 3 (Entwurf 6.3, 6.4): Zuteilungen laufen ab
/// (Handwerker nicht mehr im Betrieb, Arbeitsblock vorbei, Zeitgrenze; nur
/// die Zeitgrenze zählt als Versuch), und `Underway` ohne `craft.job` geht
/// zurück in die Schlange.
pub(crate) fn expire_assignments(world: &mut World, now: SimTime) {
    let timeout = world.resource::<CraftCatalog>().assign_timeout_ticks;
    let rows: Vec<(JobId, String, JobStatus)> = world
        .resource::<CraftJobs>()
        .active
        .values()
        .filter(|j| j.status != JobStatus::Queued)
        .map(|j| (j.id, j.district.clone(), j.status))
        .collect();
    for (id, district, status) in rows {
        let Some(agent) = status.agent() else {
            continue;
        };
        let entity = world.resource::<AgentIndex>().0.get(&agent).copied();
        match status {
            JobStatus::Assigned { at, .. } => {
                let cause = if !world
                    .resource::<CraftCatalog>()
                    .staff_of(&district)
                    .contains(&agent)
                {
                    RequeueCause::NotCraftsman
                } else if entity.is_none_or(|e| hard_work_block_end(world, e, now).is_none()) {
                    RequeueCause::BlockEnded
                } else if now.ticks() >= at.ticks() + timeout {
                    RequeueCause::Timeout
                } else {
                    continue;
                };
                world.resource_mut::<CraftJobs>().counters.assign_expired += 1;
                requeue(world, id, cause, cause == RequeueCause::Timeout, now);
            }
            JobStatus::Underway { .. } => {
                let has_task = entity
                    .and_then(|e| world.get::<CurrentTask>(e))
                    .is_some_and(|t| t.task_id == CRAFT_JOB_TASK);
                if !has_task {
                    debug_assert!(false, "Auftrag {id:?} unterwegs ohne `craft.job`");
                    requeue(world, id, RequeueCause::Invariant, false, now);
                }
            }
            JobStatus::Queued => {}
        }
    }
}

/// `maintenance_tick` Schritt 5 (Entwurf 6.3): verwirft wartende Aufträge an
/// heilen Objekten oder mit fehlendem Zahler (ohne Kosten) und teilt die
/// übrigen in FIFO-Reihenfolge dem ersten passenden Handwerker des Viertels
/// zu: ohne Auftrag, in der Schicht mit genug Restzeit, nicht in einem
/// anderen Task als der Bereitschaft, ohne Abbruchmalus auf `craft.job`.
pub(crate) fn assign_jobs(world: &mut World, now: SimTime) {
    let stale: Vec<JobId> = {
        let ledger = world.resource::<Ledger>();
        world
            .resource::<CraftJobs>()
            .active
            .values()
            .filter(|j| j.status == JobStatus::Queued)
            .filter(|j| !is_broken_object(world, j.object) || ledger.get(&j.payer).is_none())
            .map(|j| j.id)
            .collect()
    };
    for id in stale {
        cancel_stale(world, id, now);
    }
    let queued: Vec<(JobId, String, String)> = world
        .resource::<CraftJobs>()
        .active
        .values()
        .filter(|j| j.status == JobStatus::Queued)
        .map(|j| (j.id, j.district.clone(), j.type_id.clone()))
        .collect();
    for (id, district, type_id) in queued {
        let (staff, need) = {
            let catalog = world.resource::<CraftCatalog>();
            (
                catalog.staff_of(&district).to_vec(),
                catalog.labor_ticks.get(&type_id).copied().unwrap_or(0) + catalog.overhead_ticks,
            )
        };
        let Some((agent, entity)) = staff.into_iter().find_map(|agent| {
            let entity = *world.resource::<AgentIndex>().0.get(&agent)?;
            let free = !world.resource::<CraftJobs>().by_agent.contains_key(&agent);
            let in_shift = hard_work_block_end(world, entity, now)
                .is_some_and(|end| end.ticks() >= now.ticks() + need);
            let penalized = world
                .get::<crate::tasks::TaskPenalties>(entity)
                .is_some_and(|p| p.active(CRAFT_JOB_TASK, now));
            (free && in_shift && !penalized && !busy_with_other_task(world, entity))
                .then_some((agent, entity))
        }) else {
            continue;
        };
        {
            let mut jobs = world.resource_mut::<CraftJobs>();
            if let Some(job) = jobs.active.get_mut(&id) {
                job.status = JobStatus::Assigned { agent, at: now };
            }
            jobs.by_agent.insert(agent, id);
        }
        ensure_equipment(world, agent);
        world
            .resource_mut::<MaintenanceEvents>()
            .push(now, MaintenanceEventKind::Assigned { job: id, agent });
        // Untätig: im nächsten Tick neu wählen. In der Bereitschaft wählt er
        // nach deren Ende.
        if world.get::<CurrentTask>(entity).is_none()
            && world
                .get::<crate::objects::ActiveInteraction>(entity)
                .is_none()
        {
            crate::execution::schedule_wake(world, agent, entity, now + 1);
        }
    }
}

/// Füllt die Ausrüstung des Handwerkers auf je ein Stück auf (6.5):
/// getragene, eigene Posten des Haushalts, entstanden mit
/// `CreateReason::Equipment`. Idempotent; ohne Haushalt ein No-op. Ein
/// Stück ohne freien Tragplatz entsteht nicht (Issue #79); der nächste
/// Auftrag versucht es wieder.
pub(crate) fn ensure_equipment(world: &mut World, agent: AgentId) {
    let Some(&entity) = world.resource::<AgentIndex>().0.get(&agent) else {
        return;
    };
    let Some(household) = crate::economy::household_account(world, entity) else {
        return;
    };
    let capacity = CarryCapacity::of(world, entity);
    let catalog = world.resource::<GoodsCatalog>();
    // Sicht, die mit jedem neuen Stück wächst.
    let mut held = crate::goods::held_in_world(world, agent, &[]);
    let mut changes = Vec::new();
    for good in &world.resource::<CraftCatalog>().equipment {
        let has = held.iter().any(|h| {
            &h.good == good && h.status == ItemStatus::Owned && h.owner.as_ref() == Some(&household)
        });
        if has {
            continue;
        }
        let Some(slot) = choose_slot(&held, catalog.size(good), capacity, catalog) else {
            continue;
        };
        held.push(HeldGoods {
            item: None,
            good: good.clone(),
            qty: 1,
            owner: Some(household.clone()),
            status: ItemStatus::Owned,
            slot: Some(slot),
            from_task: false,
        });
        changes.push(ItemChange::Create {
            good: good.clone(),
            qty: 1,
            owner: Some(household.clone()),
            status: ItemStatus::Owned,
            at: ItemLocation::Carried { agent, slot },
            reason: CreateReason::Equipment,
        });
    }
    if changes.is_empty() {
        return;
    }
    let applied = world.resource_mut::<Items>().apply(&changes);
    debug_assert!(applied.is_ok(), "Ausrüstung abgelehnt: {applied:?}");
}

/// Haken nach dem Start eines Tasks in `apply_pick` (6.4): Hat der Agent
/// danach einen laufenden `craft.job` und einen zugeteilten Auftrag, ist der
/// Auftrag ab jetzt `Underway`. Der Aufrufer ruft ihn nur bei einem
/// laufenden Ergebnis (gestartet, unterwegs, wartend, in der Schlange).
pub(crate) fn on_task_started(world: &mut World, agent: AgentId, entity: Entity, now: SimTime) {
    if !world
        .get::<CurrentTask>(entity)
        .is_some_and(|t| t.task_id == CRAFT_JOB_TASK)
    {
        return;
    }
    let id = {
        let mut jobs = world.resource_mut::<CraftJobs>();
        let Some(&id) = jobs.by_agent.get(&agent) else {
            return;
        };
        let Some(job) = jobs.active.get_mut(&id) else {
            return;
        };
        if !matches!(job.status, JobStatus::Assigned { agent: a, .. } if a == agent) {
            return;
        }
        job.status = JobStatus::Underway { agent, since: now };
        id
    };
    world
        .resource_mut::<MaintenanceEvents>()
        .push(now, MaintenanceEventKind::Underway { job: id, agent });
}

/// Aus `abort_task` vor `drop_task` (7.3): Der Grund geht in die Zähler
/// (`Unreachable`), der Auftrag zurück in die Schlange. `OrderCancelled`
/// findet keinen Auftrag mehr.
pub(crate) fn note_abort(
    world: &mut World,
    agent: AgentId,
    task: &CurrentTask,
    reason: AbortReason,
) {
    requeue_aborted(world, agent, task, Some(reason));
}

/// Der Task von `agent` bricht gleich ab, weil sich beim Laden eines
/// Speicherstands (Notiz 0051) seine Definition geändert hat. Daran ist niemand
/// schuld: Sein Auftrag als Handwerker geht ohne Fehlversuch zurück in die
/// Schlange, seine Aufträge als Auftraggeber enden ohne Anfahrt.
pub(crate) fn release_before_abort(world: &mut World, agent: AgentId, now: SimTime) {
    let jobs = world.resource::<CraftJobs>();
    let own = jobs.by_agent.get(&agent).copied().filter(|id| {
        let job = jobs.active.get(id);
        job.is_some_and(|j| matches!(j.status, JobStatus::Underway { .. }))
    });
    let ordered: Vec<JobId> = jobs
        .active
        .values()
        .filter(|j| j.origin == JobOrigin::Task(agent))
        // Im eigenen Haus hat der Spieler ihn nicht mit einem Task vergeben (Notiz 0097).
        .filter(|j| !repair::is_own_order(world, j))
        .map(|j| j.id)
        .collect();
    if let Some(id) = own {
        world.resource_mut::<CraftJobs>().counters.requeued += 1;
        requeue(world, id, RequeueCause::TaskAborted, false, now);
    }
    for id in ordered {
        cancel_stale(world, id, now);
    }
}

/// Aus `drop_task`, dem gemeinsamen Ausgang (7.3): Endet `craft.job`, während
/// der Auftrag noch `Underway` ist, geht er zurück in die Schlange
/// (`attempts + 1`). Nach der Reparatur gibt es keinen Auftrag mehr.
pub(crate) fn on_task_dropped(world: &mut World, agent: AgentId, task: Option<&CurrentTask>) {
    if let Some(task) = task {
        requeue_aborted(world, agent, task, None);
    }
}

fn requeue_aborted(
    world: &mut World,
    agent: AgentId,
    task: &CurrentTask,
    reason: Option<AbortReason>,
) {
    if task.task_id != CRAFT_JOB_TASK {
        return;
    }
    let Some(id) = world.resource::<CraftJobs>().by_agent.get(&agent).copied() else {
        return;
    };
    let underway =
        world.resource::<CraftJobs>().active.get(&id).is_some_and(
            |j| matches!(j.status, JobStatus::Underway { agent: a, .. } if a == agent),
        );
    if !underway {
        return;
    }
    let now = world.resource::<crate::world::Clock>().now;
    {
        let counters = &mut world.resource_mut::<CraftJobs>().counters;
        counters.requeued += 1;
        if reason == Some(AbortReason::Unreachable) {
            counters.requeued_unreachable += 1;
        }
    }
    requeue(world, id, RequeueCause::TaskAborted, true, now);
}

/// Abmeldehaken aus `despawn_agent` (7.3), vor dem Austragen aus dem
/// Haushalt und vor dem Schließen der Haushaltskasse:
///
/// - Als Auftraggeber: Jeder Auftrag mit `JobOrigin::Task(agent)` wird wie
///   über `CancelOrder` storniert (Anfahrt ab `Underway`). Nur dieser Agent
///   hätte ihn stornieren können.
/// - Als Handwerker: Er verlässt den Betrieb; sein zugeteilter oder
///   laufender Auftrag geht ohne Versuch zurück in die Schlange.
/// - War er der letzte Handwerker seines Viertels, gibt der Betrieb alle
///   Aufträge des Viertels auf (wie nach `max_attempts`, ohne Kosten). Um
///   04:00 am Folgetag vergibt die Eigentümer-Regel sie neu, dann an den
///   auswärtigen Betrieb zu dessen Preis (Issue #221).
pub(crate) fn on_agent_removed(world: &mut World, agent: AgentId, now: SimTime) {
    let ordered: Vec<ObjectId> = world
        .resource::<CraftJobs>()
        .active
        .values()
        .filter(|j| j.origin == JobOrigin::Task(agent))
        .map(|j| j.object)
        .collect();
    for object in ordered {
        cancel_order(world, agent, object, now);
    }
    let emptied = {
        let mut catalog = world.resource_mut::<CraftCatalog>();
        let mut emptied = Vec::new();
        for (district, staff) in catalog.staff.iter_mut() {
            staff.retain(|&a| a != agent);
            if staff.is_empty() {
                emptied.push(district.clone());
            }
        }
        for district in &emptied {
            catalog.staff.remove(district);
        }
        emptied
    };
    if let Some(id) = world.resource::<CraftJobs>().by_agent.get(&agent).copied() {
        {
            let mut jobs = world.resource_mut::<CraftJobs>();
            let assigned = jobs
                .active
                .get(&id)
                .is_some_and(|j| matches!(j.status, JobStatus::Assigned { .. }));
            if assigned {
                jobs.counters.assign_expired += 1;
            } else {
                jobs.counters.requeued += 1;
            }
        }
        requeue(world, id, RequeueCause::NotCraftsman, false, now);
    }
    for district in emptied {
        let orphaned: Vec<JobId> = world
            .resource::<CraftJobs>()
            .active
            .values()
            .filter(|j| j.district == district)
            .map(|j| j.id)
            .collect();
        for id in orphaned {
            give_up(world, id, now);
        }
    }
}

#[cfg(test)]
mod tests;
