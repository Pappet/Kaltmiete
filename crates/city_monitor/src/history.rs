//! Aufzeichnung des Monitors: Tasks, Entscheidungen, Tagespläne und
//! Bedürfnisse jedes Bewohners über den ganzen Lauf, dazu Buchungen und
//! Kontostände je Spieltag, Raumtemperaturen, die Zeitleiste der
//! Instandhaltung, die der Mietverträge, die der Status-Effekte und die
//! Warnungen.
//!
//! Die Simulation hält nur kurze Ringpuffer (`DecisionLog` mit 16 Einträgen,
//! `Bookings`, Ereignisse bis zum Abholen). Der
//! Monitor rückt deshalb in Abschnitten von höchstens [`SAMPLE_MINUTES`]
//! Spielminuten vor und sammelt nach jedem Abschnitt ein. Alles hier ist
//! Debug-Datenhaltung des Monitors: nicht im Hash, nicht im Speicherstand.
//! Die Simulation wird nur gelesen.

use crate::warnings::{WarningLog, conditions};
use city_core::{AgentId, HouseholdId, Money, ObjectId, PlaceId, SimTime};
use city_sim::business::{BusinessCounters, Businesses};
use city_sim::craft::JobId;
use city_sim::maintenance::{DefectId, MaintenanceEvent, MaintenanceEventKind, UnitIndex, UnitKey};
use city_sim::scheduler::AgentIndex;
use city_sim::{
    AbortReason, AccountId, Booking, BookingPurpose, DayPlan, DayPlans, Decision, GoodsCounters,
    HouseholdMember, Households, Identity, Items, Ledger, Party, RentEvent, RentEventKind,
    SimWorld, StatusEffects, StatusEvent, StatusEventKind, TaskEvent, TaskEventKind,
};
use std::collections::BTreeMap;
use std::fmt;

/// Raster der Bedürfnis-Abtastung und größter Vorlauf am Stück.
pub const SAMPLE_MINUTES: u64 = 10;

/// Nächster Punkt des Rasters nach `now`: Bis dahin rückt der Monitor höchstens
/// vor, bevor er einsammelt.
pub(crate) fn next_sample(now: SimTime) -> SimTime {
    let step = SAMPLE_MINUTES * SimTime::TICKS_PER_MINUTE;
    SimTime::from_ticks((now.ticks() / step + 1) * step)
}

/// Art einer Phase innerhalb eines Task-Balkens (Issue #48 / #49).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskPhaseKind {
    /// Weg zum Ziel.
    Travel,
    /// Interaktion am Ziel.
    Interaction,
    /// In einer Warteschlange (`TaskPhase::Queued`).
    Queued,
    /// Wartet am Slot einer Mehrpersonen-Interaktion auf Mitakteure
    /// (`TaskPhase::AwaitingPartners`).
    AwaitingPartners,
    /// Wartet in einem `StepDef::Wait`-Schritt (`TaskPhase::Waiting`).
    Waiting,
}

/// Zeitabschnitt einer Phase innerhalb eines [`TaskBar`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskPhaseSpan {
    pub kind: TaskPhaseKind,
    /// Interaktions- oder Task-ID der Phase.
    pub label: String,
    /// Zugehöriges Objekt (Schlange bei `Queued`, sonst Zielobjekt).
    pub object: Option<ObjectId>,
    pub start: SimTime,
    /// Ende der Phase; `None`, solange sie läuft.
    pub end: Option<SimTime>,
    /// Bei `Queued`: Warteplatz beim Einreihen (ab 0) und geschätzte
    /// Wartezeit in Ticks.
    pub queue_info: Option<(u16, u64)>,
    /// Wurde der Task während dieser Phase abgebrochen?
    pub aborted: bool,
}

/// Ein Task eines Bewohners: Weg (Start bis Ankunft), Warten/Schlange und
/// Interaktion (Ankunft bis Ende). Bei mehrschrittigen Tasks (Notiz 0021)
/// beschreiben `interaction` und `object` das Ziel des ersten
/// `Interact`-Schritts wie `CandidateScore`; die Ankunft ist die erste am Ziel.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskBar {
    /// Task-ID (z. B. `shop.buy_bread` oder `oven.bake`).
    pub task_id: String,
    /// Interaktion des ersten `Interact`-Schritts; bis dahin die Task-ID.
    pub interaction: String,
    /// Objekt des ersten `Interact`-Schritts; `None`, solange der Task noch
    /// keins erreicht hat (erster Schritt `GoTo` oder `Wait`).
    pub object: Option<ObjectId>,
    pub start: SimTime,
    /// Ankunft am Objekt; `None`, solange (oder weil) der Agent unterwegs war.
    pub arrived: Option<SimTime>,
    /// Ende; `None`, solange der Task läuft.
    pub end: Option<SimTime>,
    pub aborted: Option<AbortReason>,
    /// Waren des Tasks als Textzeilen (Issue #49): „nimmt bread“, „zahlt
    /// 3,50 € an mini/bakery“, „gibt bread zurück (Ungeduld)“.
    pub goods: Vec<String>,
    /// Zeitliche Phasen des Tasks in Reihenfolge (Weg, Interaktion, Schlange,
    /// Warten auf Mitakteure).
    pub phases: Vec<TaskPhaseSpan>,
}

/// Bedürfniswerte zu einem Zeitpunkt.
#[derive(Clone, Debug, PartialEq)]
pub struct NeedSample {
    pub at: SimTime,
    pub values: BTreeMap<String, f32>,
}

/// Haushalt und Wohnung eines Bewohners.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeRef {
    pub household: HouseholdId,
    pub unit: UnitKey,
}

/// Ein Status-Effekt eines Bewohners vom Beginn bis zum Ende.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusSpan {
    /// Effekt-ID (z. B. `cold`).
    pub status: String,
    pub since: SimTime,
    /// Genesung oder Wegzug; `None`, solange der Effekt läuft.
    pub end: Option<SimTime>,
    /// Intensität 0–1: beim Beginn, dann je Rasterpunkt. Lief der Effekt schon
    /// vor der Aufzeichnung, fehlt der Anfang.
    pub samples: Vec<(SimTime, f32)>,
}

/// Alles Aufgezeichnete eines Bewohners.
#[derive(Clone, Debug, Default)]
pub struct AgentHistory {
    /// Voller Name: Die Simulation vergisst ihn mit dem Wegzug. Leer, bis er
    /// erfasst ist.
    pub name: String,
    pub home: Option<HomeRef>,
    /// Zeitpunkt des Wegzugs; ohne geordneten Auszug der erste Abschnitt, in
    /// dem der Bewohner fehlt. Ein dabei laufender Task kann offen bleiben.
    pub left: Option<SimTime>,
    pub tasks: Vec<TaskBar>,
    /// Alle Entscheidungen in zeitlicher Reihenfolge.
    pub decisions: Vec<Decision>,
    /// Entscheidungen, die verloren gingen, weil der Ringpuffer zwischen zwei
    /// Abschnitten übergelaufen ist (sollte 0 bleiben).
    pub lost_decisions: bool,
    /// Tagespläne nach Spieltag.
    pub plans: BTreeMap<u64, DayPlan>,
    pub needs: Vec<NeedSample>,
    /// Status-Effekte in der Reihenfolge ihres Beginns.
    pub status: Vec<StatusSpan>,
}

impl AgentHistory {
    /// Bis wann die Aufzeichnung reicht: `now`, nach einem Wegzug dessen
    /// Zeitpunkt. Was dabei offen blieb, endet dort und läuft nicht weiter.
    pub fn until(&self, now: SimTime) -> SimTime {
        self.left.unwrap_or(now)
    }

    /// Schreibt die jetzige Intensität laufender Effekte fort. Ein Effekt, der
    /// schon vor der Aufzeichnung begann, bekommt hier seine Spanne.
    fn sample_status(&mut self, now: SimTime, effects: &StatusEffects) {
        for (id, active) in &effects.active {
            let known = self
                .status
                .iter_mut()
                .rfind(|s| s.status == *id && s.since == active.since);
            let sample = (now, active.intensity);
            match known {
                Some(span) if span.samples.last().is_some_and(|&(at, _)| at >= now) => {}
                Some(span) => span.samples.push(sample),
                None => self.status.push(StatusSpan {
                    status: id.clone(),
                    since: active.since,
                    end: None,
                    samples: vec![sample],
                }),
            }
        }
    }
}

/// Art einer Buchung im Monitor: [`BookingPurpose`] ohne die IDs darin.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FlowKind {
    Wage,
    Pension,
    SocialBenefit,
    Interaction,
    MovingAway,
    Purchase,
    Wholesale,
    Ingredients,
    WalkIn,
    Repair,
    CallOut,
    Rent,
    Utilities,
    HousingBenefit,
    /// Mietkaution, bei Vertragsende mit dem Rückstand verrechnet.
    RentDepositSettlement,
    /// Rest der Mietkaution an den Mieter.
    RentDepositRefund,
    DepositDelivery,
    DepositPayout,
    DepositRefund,
    WalkInDrinks,
    WalkInDeposit,
    Gig,
    /// Kaution des Spielers für eine neu gemietete Wohnung.
    RentDepositPaid,
    StorageFee,
    /// Hauskauf des Spielers: Anzahlung und Nebenkosten, Raten, Grundsteuer.
    HousePurchase,
    HouseRate,
    PropertyTax,
    /// Erspartes neuer Mieter.
    MovingIn,
    /// Zweck ohne eigene Art, unter seinem Variantennamen.
    Other(String),
}

/// Art zum Zweck einer Buchung. Ein Zweck, den der Monitor nicht kennt, geht
/// nicht verloren, sondern erscheint unter seinem Namen.
pub fn flow_kind(purpose: &BookingPurpose) -> FlowKind {
    match purpose {
        BookingPurpose::Wage(_) => FlowKind::Wage,
        BookingPurpose::Pension(_) => FlowKind::Pension,
        BookingPurpose::SocialBenefit => FlowKind::SocialBenefit,
        BookingPurpose::Interaction(_) => FlowKind::Interaction,
        BookingPurpose::MovingAway => FlowKind::MovingAway,
        BookingPurpose::Purchase { .. } => FlowKind::Purchase,
        BookingPurpose::Wholesale { .. } => FlowKind::Wholesale,
        BookingPurpose::Ingredients { .. } => FlowKind::Ingredients,
        BookingPurpose::WalkIn => FlowKind::WalkIn,
        BookingPurpose::Repair { .. } => FlowKind::Repair,
        BookingPurpose::CallOut { .. } => FlowKind::CallOut,
        BookingPurpose::Rent { .. } => FlowKind::Rent,
        BookingPurpose::Utilities { .. } => FlowKind::Utilities,
        BookingPurpose::HousingBenefit { .. } => FlowKind::HousingBenefit,
        BookingPurpose::RentDepositSettlement { .. } => FlowKind::RentDepositSettlement,
        BookingPurpose::RentDepositRefund { .. } => FlowKind::RentDepositRefund,
        BookingPurpose::DepositDelivery { .. } => FlowKind::DepositDelivery,
        BookingPurpose::DepositPayout => FlowKind::DepositPayout,
        BookingPurpose::DepositRefund => FlowKind::DepositRefund,
        BookingPurpose::WalkInDrinks => FlowKind::WalkInDrinks,
        BookingPurpose::WalkInDeposit => FlowKind::WalkInDeposit,
        BookingPurpose::Gig => FlowKind::Gig,
        BookingPurpose::RentDepositPaid { .. } => FlowKind::RentDepositPaid,
        BookingPurpose::StorageFee => FlowKind::StorageFee,
        BookingPurpose::HousePurchase => FlowKind::HousePurchase,
        BookingPurpose::HouseRate => FlowKind::HouseRate,
        BookingPurpose::PropertyTax => FlowKind::PropertyTax,
        BookingPurpose::MovingIn => FlowKind::MovingIn,
        other => FlowKind::Other(variant_name(other)),
    }
}

/// Name der Enum-Variante aus der Debug-Ausgabe, ohne ihre Felder.
pub(crate) fn variant_name(value: &impl fmt::Debug) -> String {
    let text = format!("{value:?}");
    let end = text.find(['(', '{', ' ']).unwrap_or(text.len());
    text[..end].to_owned()
}

impl FlowKind {
    /// Etikett in den Tabellen.
    pub fn label(&self) -> &str {
        match self {
            FlowKind::Wage => "Löhne",
            FlowKind::Pension => "Renten",
            FlowKind::SocialBenefit => "Sozialleistung",
            FlowKind::Interaction => "Interaktionen",
            FlowKind::MovingAway => "Wegzug",
            FlowKind::Purchase => "Einkäufe",
            FlowKind::Wholesale => "Großhandel",
            FlowKind::Ingredients => "Zutaten",
            FlowKind::WalkIn => "Laufkundschaft",
            FlowKind::Repair => "Reparaturen",
            FlowKind::CallOut => "Anfahrten",
            FlowKind::Rent => "Mieten",
            FlowKind::Utilities => "Nebenkosten",
            FlowKind::HousingBenefit => "Wohnkostenanteil",
            FlowKind::RentDepositSettlement => "Kaution an Eigentümer",
            FlowKind::RentDepositRefund => "Kaution zurück",
            FlowKind::DepositDelivery => "Pfand auf Lieferungen",
            FlowKind::DepositPayout => "Pfandauszahlung",
            FlowKind::DepositRefund => "Pfanderstattung",
            FlowKind::WalkInDrinks => "Getränke an Laufkundschaft",
            FlowKind::WalkInDeposit => "Pfand von Laufkundschaft",
            FlowKind::Gig => "Gelegenheitsjob",
            FlowKind::RentDepositPaid => "Kaution vom Mieter",
            FlowKind::StorageFee => "Lagergebühr",
            FlowKind::HousePurchase => "Hauskauf",
            FlowKind::HouseRate => "Hausraten",
            FlowKind::PropertyTax => "Grundsteuer",
            FlowKind::MovingIn => "Zuzug",
            FlowKind::Other(name) => name,
        }
    }
}

/// Schlüssel einer Summe in [`MoneyDay::flows`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FlowKey {
    pub kind: FlowKind,
    pub from: Party,
    pub to: Party,
}

/// Summe und Anzahl gleichartiger Buchungen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlowSum {
    pub amount: Money,
    pub count: u64,
}

/// Buchungen eines Spieltags.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MoneyDay {
    /// Angenommene Buchungen nach (Art, Zahler, Empfänger).
    pub flows: BTreeMap<FlowKey, FlowSum>,
    /// Abgelehnte Buchungen in zeitlicher Reihenfolge.
    pub rejected: Vec<Booking>,
}

impl MoneyDay {
    /// Sortiert eine Buchung ein. Abgelehnte haben kein Geld bewegt und
    /// zählen in keiner Summe.
    pub fn record(&mut self, booking: &Booking) {
        if booking.result.is_err() {
            self.rejected.push(booking.clone());
            return;
        }
        let key = FlowKey {
            kind: flow_kind(&booking.purpose),
            from: booking.from.clone(),
            to: booking.to.clone(),
        };
        let sum = self.flows.entry(key).or_default();
        sum.amount += booking.amount;
        sum.count += 1;
    }
}

/// Temperaturen auf dem Raster der Abtastung.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClimateHistory {
    pub times: Vec<SimTime>,
    pub outside: Vec<f32>,
    /// Nur Innenräume; je Ort ein Wert je Eintrag in `times`.
    pub rooms: BTreeMap<PlaceId, Vec<f32>>,
}

impl ClimateHistory {
    /// Hängt die jetzigen Temperaturen an, je Zeitpunkt höchstens einmal.
    fn record(&mut self, sim: &SimWorld) {
        let now = sim.now();
        if self.times.last().is_some_and(|&t| t >= now) {
            return;
        }
        let climate = sim.room_climate();
        self.times.push(now);
        self.outside.push(climate.outside());
        // Innenräume gehören immer zu einer Einheit.
        for &place in sim.world().resource::<UnitIndex>().by_place.keys() {
            if let Some(room) = climate.place(place).filter(|c| c.indoor) {
                self.rooms.entry(place).or_default().push(room.temp);
            }
        }
    }
}

/// Ereignis der Instandhaltung mit seinem Objekt. Die Simulation nennt je
/// nach Art nur den Defekt oder den Auftrag, und beide verschwinden dort
/// später.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectEvent {
    pub at: SimTime,
    /// `None` nur, wenn das Ereignis sich keinem Objekt zuordnen ließ.
    pub object: Option<ObjectId>,
    pub kind: MaintenanceEventKind,
}

/// Aufzeichnung aller Bewohner und täglicher Zählerstände.
#[derive(Clone, Debug, Default)]
pub struct History {
    pub agents: BTreeMap<AgentId, AgentHistory>,
    /// Stand der `GoodsCounters` zu Beginn jedes Spieltags (0-basiert), für
    /// Tagesdifferenzen im Warenzähler-Panel.
    pub goods_at_day_start: BTreeMap<u64, GoodsCounters>,
    /// Kontenbuch zu Beginn jedes Spieltags.
    pub ledger_at_day_start: BTreeMap<u64, Ledger>,
    /// Betriebszähler zu Beginn jedes Spieltags.
    pub business_at_day_start: BTreeMap<u64, BTreeMap<AccountId, BusinessCounters>>,
    /// Buchungen je Spieltag, zusammengefasst.
    pub money: BTreeMap<u64, MoneyDay>,
    /// Buchungen, die der Ringpuffer vor dem Abholen verdrängt hat (soll 0
    /// sein).
    pub lost_bookings: u64,
    pub climate: ClimateHistory,
    /// Zeitleiste der Instandhaltung in zeitlicher Reihenfolge.
    pub maintenance: Vec<ObjectEvent>,
    /// Zeitleiste der Mietverträge in zeitlicher Reihenfolge.
    pub rent: Vec<RentEvent>,
    /// Zeitleiste der Status-Effekte in zeitlicher Reihenfolge.
    pub status: Vec<StatusEvent>,
    pub warnings: WarningLog,
    /// Objekt je Auftrag, auch nach dessen Ende.
    job_objects: BTreeMap<JobId, ObjectId>,
}

impl History {
    /// Beginnt die Aufzeichnung und schaltet das Entscheidungsprotokoll der
    /// Simulation ein (ändert keine Entscheidung).
    pub fn start(sim: &mut SimWorld) -> Self {
        sim.set_decision_logging(true);
        let mut history = Self::default();
        history.collect(sim);
        history
    }

    /// Simuliert bis `target` (exklusive) und sammelt unterwegs ein.
    pub fn advance(&mut self, sim: &mut SimWorld, target: SimTime) {
        while sim.now() < target {
            sim.run_until(next_sample(sim.now()).min(target), true);
            self.collect(sim);
        }
    }

    fn collect(&mut self, sim: &mut SimWorld) {
        for event in sim.drain_task_events() {
            self.apply_event(&event);
        }
        for booking in sim.drain_bookings() {
            self.money
                .entry(booking.at.day())
                .or_default()
                .record(&booking);
        }
        self.lost_bookings = sim.bookings().dropped;
        let events = sim.drain_maintenance_events();
        self.collect_maintenance(sim, events);
        let events = sim.drain_rent_events();
        self.collect_rent(events);
        for event in sim.drain_status_events() {
            self.apply_status(event);
        }
        let now = sim.now();
        let sample = now
            .ticks()
            .is_multiple_of(SAMPLE_MINUTES * SimTime::TICKS_PER_MINUTE);
        if sample {
            self.climate.record(sim);
        }
        let world = sim.world();
        self.goods_at_day_start
            .entry(now.day())
            .or_insert_with(|| world.resource::<Items>().counters().clone());
        // `run_until` rechnet exklusiv: Dieser Stand liegt vor dem Tick 00:00,
        // und dessen Buchungen tragen schon den neuen Tag.
        self.ledger_at_day_start
            .entry(now.day())
            .or_insert_with(|| sim.ledger().clone());
        self.business_at_day_start
            .entry(now.day())
            .or_insert_with(|| {
                let businesses = &world.resource::<Businesses>().by_account;
                businesses
                    .iter()
                    .map(|(account, state)| (account.clone(), state.counters.clone()))
                    .collect()
            });
        for (&id, &entity) in &world.resource::<AgentIndex>().0 {
            let agent = self.agents.entry(id).or_default();
            if agent.name.is_empty()
                && let Some(identity) = world.get::<Identity>(entity)
            {
                agent.name = identity.full_name();
            }
            if agent.home.is_none()
                && let Some(member) = world.get::<HouseholdMember>(entity)
                && let Some(household) = world.resource::<Households>().0.get(&member.0)
            {
                agent.home = Some(HomeRef {
                    household: member.0,
                    unit: UnitKey(format!("{}/{}", household.district, household.unit)),
                });
            }
            if let Some(log) = sim.decision_log(entity) {
                let start = match agent.decisions.last() {
                    None => 0,
                    Some(last) => match log.entries.iter().rposition(|d| d == last) {
                        Some(i) => i + 1,
                        None => {
                            agent.lost_decisions |= !log.entries.is_empty();
                            0
                        }
                    },
                };
                agent
                    .decisions
                    .extend(log.entries.iter().skip(start).cloned());
            }
            if let Some(plans) = world.get::<DayPlans>(entity) {
                for plan in [&plans.current, &plans.next] {
                    if let Some(day) = plan.day {
                        agent.plans.insert(day, plan.clone());
                    }
                }
            }
            if sample
                && agent.needs.last().is_none_or(|s| s.at < now)
                && let Some(needs) = sim.needs_now(entity)
            {
                agent.needs.push(NeedSample {
                    at: now,
                    values: needs.values,
                });
            }
            if sample && let Some(effects) = world.get::<StatusEffects>(entity) {
                agent.sample_status(now, effects);
            }
        }
        let living = &world.resource::<AgentIndex>().0;
        for (id, agent) in &mut self.agents {
            if living.contains_key(id) {
                continue;
            }
            let left = *agent.left.get_or_insert(now);
            // Mit dem Wegzug endet ein Effekt ohne Ereignis.
            for span in agent.status.iter_mut().filter(|s| s.end.is_none()) {
                span.end = Some(left);
            }
        }
        // Erst jetzt: Die Warnungen lesen die Bedürfnisse dieses Punkts.
        if sample {
            let conditions = conditions(sim, self);
            self.warnings.update(now, conditions);
        }
    }

    /// Ordnet abgeholte Ereignisse der Instandhaltung ihrem Objekt zu.
    fn collect_maintenance(&mut self, sim: &SimWorld, events: Vec<MaintenanceEvent>) {
        // Behobene Defekte bleiben Tage in `closed`, abgeholt wird alle zehn
        // Minuten: Jeder Defekt eines Ereignisses ist noch da.
        let defects = sim.defects();
        let of_defect = |id| {
            let defect = defects.open.get(&id).or_else(|| defects.closed.get(&id));
            defect.map(|d| d.object)
        };
        let active = &sim.craft_jobs().active;
        self.job_objects
            .extend(active.iter().map(|(&id, job)| (id, job.object)));
        for MaintenanceEvent { at, kind } in events {
            let named = match &kind {
                MaintenanceEventKind::Failed { object, .. }
                | MaintenanceEventKind::Repaired { object, .. }
                | MaintenanceEventKind::RepairedFromOutside { object, .. } => Some(*object),
                other => event_defect(other).and_then(of_defect),
            };
            let job = event_job(&kind);
            // Der Auftrag kann beim Abholen schon beendet sein.
            if let (Some(job), Some(object)) = (job, named) {
                self.job_objects.insert(job, object);
            }
            let object = named.or_else(|| self.job_objects.get(&job?).copied());
            self.maintenance.push(ObjectEvent { at, object, kind });
        }
    }

    fn collect_rent(&mut self, events: Vec<RentEvent>) {
        for event in &events {
            if let RentEventKind::Ended { members, .. } = &event.kind {
                for &member in members {
                    self.agents.entry(member).or_default().left = Some(event.at);
                }
            }
        }
        self.rent.extend(events);
    }

    /// Öffnet und schließt die Spannen der Status-Effekte.
    pub(crate) fn apply_status(&mut self, event: StatusEvent) {
        let spans = &mut self.agents.entry(event.agent).or_default().status;
        match &event.kind {
            StatusEventKind::Started {
                status, intensity, ..
            } => spans.push(StatusSpan {
                status: status.clone(),
                since: event.at,
                end: None,
                samples: vec![(event.at, *intensity)],
            }),
            StatusEventKind::Ended { status, since } => {
                let ended = |s: &&mut StatusSpan| s.status == *status && s.since == *since;
                if let Some(span) = spans.iter_mut().rfind(ended) {
                    span.end = Some(event.at);
                }
            }
            StatusEventKind::SickNote { .. } | StatusEventKind::WageLost { .. } => {}
        }
        self.status.push(event);
    }

    pub(crate) fn apply_event(&mut self, event: &TaskEvent) {
        if let TaskEventKind::Aborted(reason) = event.kind {
            self.warnings
                .record_abort(event.at, event.agent, &event.task_id, reason);
        }
        let tasks = &mut self.agents.entry(event.agent).or_default().tasks;
        let close_phase = |task: &mut TaskBar, at: SimTime| {
            if let Some(phase) = task.phases.last_mut().filter(|p| p.end.is_none()) {
                if phase.kind == TaskPhaseKind::Waiting && phase.start == at {
                    task.phases.pop();
                } else {
                    phase.end = Some(at);
                }
            }
        };
        let open = tasks.last_mut().filter(|t| t.end.is_none());
        match &event.kind {
            TaskEventKind::Started { .. } => {
                if let Some(previous) = open {
                    close_phase(previous, event.at);
                    previous.end = Some(event.at);
                }
                tasks.push(TaskBar {
                    task_id: event.task_id.clone(),
                    interaction: event
                        .interaction_id
                        .clone()
                        .unwrap_or_else(|| event.task_id.clone()),
                    object: event.object_id,
                    start: event.at,
                    arrived: None,
                    end: None,
                    aborted: None,
                    goods: Vec::new(),
                    phases: Vec::new(),
                });
            }
            TaskEventKind::StepStarted { route_ticks } => {
                if let Some(task) = open {
                    close_phase(task, event.at);
                    if *route_ticks > 0 {
                        let label = event
                            .interaction_id
                            .clone()
                            .unwrap_or_else(|| event.task_id.clone());
                        task.phases.push(TaskPhaseSpan {
                            kind: TaskPhaseKind::Travel,
                            label,
                            object: event.object_id,
                            start: event.at,
                            end: None,
                            queue_info: None,
                            aborted: false,
                        });
                    } else if event.interaction_id.is_none() && event.object_id.is_none() {
                        // `StepDef::Wait` (ohne Zielobjekt/Interaktion) öffnet eine
                        // Wartephase; ein sofort abgeschlossener 0-Tick-Schritt
                        // (`GoTo` am selben Ort, erfülltes `Wait`, direktes
                        // `QueueJoined`) räumt sie in `close_phase` wieder ab.
                        task.phases.push(TaskPhaseSpan {
                            kind: TaskPhaseKind::Waiting,
                            label: event.task_id.clone(),
                            object: None,
                            start: event.at,
                            end: None,
                            queue_info: None,
                            aborted: false,
                        });
                    }
                }
            }
            TaskEventKind::Arrived { .. } => {
                if let Some(task) = open {
                    if task.arrived.is_none() {
                        task.arrived = Some(event.at);
                        if task.object.is_none()
                            && let Some(interaction) = &event.interaction_id
                        {
                            task.interaction = interaction.clone();
                            task.object = event.object_id;
                        }
                    }
                    close_phase(task, event.at);
                    let label = event
                        .interaction_id
                        .clone()
                        .unwrap_or_else(|| task.interaction.clone());
                    task.phases.push(TaskPhaseSpan {
                        kind: TaskPhaseKind::Interaction,
                        label,
                        object: event.object_id.or(task.object),
                        start: event.at,
                        end: None,
                        queue_info: None,
                        aborted: false,
                    });
                }
            }
            TaskEventKind::AwaitingPartners { .. } => {
                if let Some(task) = open {
                    close_phase(task, event.at);
                    let label = event
                        .interaction_id
                        .clone()
                        .unwrap_or_else(|| task.interaction.clone());
                    task.phases.push(TaskPhaseSpan {
                        kind: TaskPhaseKind::AwaitingPartners,
                        label,
                        object: event.object_id.or(task.object),
                        start: event.at,
                        end: None,
                        queue_info: None,
                        aborted: false,
                    });
                }
            }
            TaskEventKind::QueueJoined {
                queue,
                position,
                expected_wait_ticks,
            } => {
                if let Some(task) = open {
                    close_phase(task, event.at);
                    task.phases.push(TaskPhaseSpan {
                        kind: TaskPhaseKind::Queued,
                        label: task.task_id.clone(),
                        object: Some(*queue),
                        start: event.at,
                        end: None,
                        queue_info: Some((*position, *expected_wait_ticks)),
                        aborted: false,
                    });
                }
            }
            TaskEventKind::QueueLeft { .. } | TaskEventKind::StepFinished => {
                if let Some(task) = open {
                    close_phase(task, event.at);
                }
            }
            TaskEventKind::Finished => {
                if let Some(task) = open {
                    close_phase(task, event.at);
                    task.end = Some(event.at);
                }
            }
            TaskEventKind::Aborted(reason) => {
                if let Some(task) = open {
                    if let Some(phase) = task.phases.last_mut().filter(|p| p.end.is_none()) {
                        phase.end = Some(event.at);
                        phase.aborted = true;
                    }
                    task.end = Some(event.at);
                    task.aborted = Some(*reason);
                }
            }
            // Kompensationen und Unterbrechungen (Issue #48) ändern den Balken nicht.
            TaskEventKind::CompensationRan { .. } | TaskEventKind::InterruptedBy { .. } => {}
            TaskEventKind::GoodsTaken { .. }
            | TaskEventKind::GoodsPaid { .. }
            | TaskEventKind::GoodsReturned { .. } => {
                // `GoodsReturned` nach einem Abbruch folgt im selben Tick auf
                // `Aborted` (das `task.end` bereits setzt).
                let target = tasks.last_mut().filter(|t| {
                    t.end.is_none() || (t.end == Some(event.at) && t.task_id == event.task_id)
                });
                if let (Some(task), Some(line)) = (target, goods_line(&event.kind)) {
                    task.goods.push(line);
                }
            }
        }
    }
}

/// Defekt, den ein Ereignis der Instandhaltung nennt.
fn event_defect(kind: &MaintenanceEventKind) -> Option<DefectId> {
    match kind {
        MaintenanceEventKind::Failed { defect, .. }
        | MaintenanceEventKind::Reported { defect, .. }
        | MaintenanceEventKind::Deferred { defect, .. } => Some(*defect),
        MaintenanceEventKind::Ordered { defect, .. } => *defect,
        _ => None,
    }
}

/// Auftrag, den ein Ereignis der Instandhaltung nennt.
fn event_job(kind: &MaintenanceEventKind) -> Option<JobId> {
    match kind {
        MaintenanceEventKind::Ordered { job, .. }
        | MaintenanceEventKind::Assigned { job, .. }
        | MaintenanceEventKind::Underway { job, .. }
        | MaintenanceEventKind::Requeued { job, .. }
        | MaintenanceEventKind::GaveUp { job, .. }
        | MaintenanceEventKind::Cancelled { job, .. }
        | MaintenanceEventKind::Unpaid { job, .. }
        | MaintenanceEventKind::RepairedFromOutside { job, .. } => Some(*job),
        MaintenanceEventKind::Repaired { job, .. } => *job,
        _ => None,
    }
}

/// Textzeile eines Waren-Ereignisses (Issue #49, Entwurf 8.4).
pub fn goods_line(kind: &TaskEventKind) -> Option<String> {
    match kind {
        TaskEventKind::GoodsTaken { good, .. } => Some(format!("nimmt {good}")),
        TaskEventKind::GoodsPaid {
            business, amount, ..
        } => {
            let business = match business {
                city_sim::AccountId::Business(key) => key.clone(),
                other => other.to_string(),
            };
            Some(format!("zahlt {amount} an {business}"))
        }
        TaskEventKind::GoodsReturned { good, cause, .. } => {
            Some(format!("gibt {good} zurück ({})", cause.as_str()))
        }
        _ => None,
    }
}
