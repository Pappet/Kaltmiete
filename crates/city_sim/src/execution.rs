//! Abstrakte Ausführung, Ebene 3 des NPC-Modells in LOD 2 (Umsetzungsplan M1,
//! Aufgabe 1.8, und M2, Aufgabe 2.1; Projektplan „Ebene 3: Ausführung“,
//! „Zusammengesetzte Aktionen (Tasks)“, „Ebene A: Ortsgraph“).
//!
//! Ein gewählter Task ([`CurrentTask`]) wird Schritt für Schritt abgearbeitet
//! (Notiz 0021). Ein-Schritt-Interaktionen sind Tasks mit einem Schritt und
//! laufen über denselben Weg.
//!
//! - **`Interact`:** Ziel bestimmen (gebundenes Objekt oder Objektwahl am
//!   gebundenen Ort), den Slot vor dem Losgehen reservieren, reisen, am Ziel
//!   die Interaktion über den Vertrag starten (`objects::start_or_join`).
//!   Die Reservierung geht dabei in die Belegung über; die Invariante aus
//!   Notiz 0009 gilt je Schritt. Bei einer Mehrpersonen-Interaktion wartet
//!   der Agent am belegten Slot auf die übrigen Akteure
//!   ([`TaskPhase::AwaitingPartners`], `crate::joint`).
//! - **`GoTo`:** zum gebundenen Ort reisen, ohne Reservierung.
//! - **`Wait`:** die Bedingung an ausgerichteten Ticks prüfen
//!   ([`WAIT_POLL_TICKS`]); nach dem Zeitlimit Abbruch.
//! - **`FirstOf`**, **`WeightedOf`** und **`SubTask`** werden beim Erreichen
//!   aufgelöst und sind
//!   keine eigenen Schritte im Zähler `CurrentTask::step`.
//!
//! **Reisen** laufen Kante für Kante über den Ortsgraph. Jede Ankunft ist ein
//! Ereignis (`next_wake`); erst dann wechselt [`Location`]. Die Ankunftszeit
//! ist Abfahrt plus Summe der Kantenkosten, genau wie bei der Bewertung.
//! Zugang (inklusive Sperren und Öffnungszeiten) wird beim Betreten jedes
//! Orts zur Ankunftszeit geprüft. Ist der nächste Ort gesperrt, wird ab dem
//! aktuellen Ort neu geroutet; gibt es keinen Weg mehr, bricht der Task mit
//! „Ziel unerreichbar“ ab und der Agent wählt im Folgetick neu.
//!
//! **Abschluss eines Schritts:** Bindings (`bind`) setzen, Kompensationen
//! registrieren (`compensate`) oder erledigen (`discharges`), dann im selben
//! Tick den nächsten Schritt beginnen. Nach dem letzten Schritt endet der Task.
//!
//! **Abbruch** ([`abort_task`]): Alle registrierten, nicht erledigten
//! Kompensationen laufen genau einmal in umgekehrter Reihenfolge, die
//! Reservierung wird immer freigegeben (`drop_task`), und der Task bekommt für
//! `abort_cooldown_minutes` einen Malus ([`TaskPenalties`]), sofern der Grund ihn
//! verlangt ([`AbortReason::penalizes`]; nicht bei einer Unterbrechung und
//! nicht, wenn ein Mitakteur eine laufende Interaktion abbricht).
//!
//! [`TaskEvents`] protokolliert Beginn, Schritte, Abschluss, Abbruch und
//! Kompensationen für Monitor und Report; die Ereignisse gehen nicht in Hash
//! und Speicherstand.

use crate::ai::{
    DecisionLog, DecisionRules, DecisionTrigger, KnownPlaces, Location, PlaceIndex, Routes,
    VisitedPlaces, agent_access, agent_is_staff_at, resolve_binding_source_in_world,
    shop_conditions_hold_in_world, task_conditions_hold_in_world,
};
use crate::business::substitute::current_role;
use crate::choice;
use crate::determinism::StateHasher;
use crate::economy::AccountId;
use crate::events::{self, EventKind};
use crate::goods::empties::{EmptiesEventKind, EmptiesEvents, EmptiesFate};
use crate::goods::{ActorInWorld, GoodsError, Items, ReturnCause};
use crate::item_actions::{self, ItemTarget};
use crate::joint::{QueueRules, leave_joint};
use crate::objects::{
    InteractionContext, InteractionError, JoinOutcome, cancel_interaction, start_or_join,
};
use crate::queues::{
    Arrival, Queues, admissible_objects, admission_failure, is_full, patience_in_world,
    select_queue, service_ready, touch_object, touch_unit,
};
use crate::reservations::{ReservationKey, Reservations};
use crate::scheduler::{AgentIndex, DueAgents, SimLod, WakeQueue};
use crate::tasks::{
    ActorSide, Binding, CompensationKind, InteractionMatch, RegisteredCompensation, StepTarget,
    TaskFrame, TaskPenalties, WAIT_POLL_TICKS, binding_place, select_object, target_at_object,
    target_startable, task_spec, wait_condition_holds,
};
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::{AccessContext, BindingSource, EMPTIES_CHOICE, StepDef};
use city_core::rules::Condition;
use city_core::{AgentId, ItemId, Money, ObjectId, PlaceId, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Objekt-Flag „defekt“ (Abbruchgrund [`AbortReason::ObjectBroken`]).
const BROKEN_FLAG: &str = "broken";

/// Höchstzahl gepufferter [`TaskEvent`]s; ältere fallen heraus.
pub const TASK_EVENT_CAPACITY: usize = 4096;

/// Phase des laufenden Schritts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskPhase {
    /// Unterwegs: `next` wird bei `leg_arrival` erreicht, danach folgen die
    /// Orte in `remaining` bis zum Ziel.
    Travelling {
        next: PlaceId,
        leg_arrival: SimTime,
        remaining: Vec<PlaceId>,
    },
    /// Am Ziel; die Interaktion endet bei `ends_at`.
    Interacting { ends_at: SimTime },
    /// `Wait`-Schritt: Die Bedingung wird im Takt [`WAIT_POLL_TICKS`] geprüft,
    /// spätestens bei `until` bricht der Task ab.
    Waiting { until: SimTime },
    /// Am Slot einer Mehrpersonen-Interaktion, die übrigen Pflicht-Akteure
    /// fehlen noch (Issue #48). Spätestens bei `until` bricht der Task mit
    /// [`AbortReason::PartnerMissing`] ab.
    AwaitingPartners { until: SimTime },
    /// `Queue`-Schritt: in der Warteschlange `queue` (Issue #48). Spätestens
    /// bei der Ungeduldsgrenze `until` bricht der Task mit
    /// [`AbortReason::Impatience`] ab.
    Queued { queue: ObjectId, until: SimTime },
}

/// Gewählter Task eines Agenten. Gehört zum Zustand und geht vollständig in
/// den Hash (Schritt, Rahmen mit Bindings, Kompensationen, Höchstdauer).
#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrentTask {
    /// Task-ID; bei Ein-Schritt-Tasks die Interaktions-ID.
    pub task_id: String,
    /// Ziel des laufenden `Interact`-Schritts (bei `GoTo` und `Wait` keins).
    pub target: Option<StepTarget>,
    /// Ort, zu dem der laufende Schritt führt (bei `Interact` der Ort des
    /// Objekts, bei `Wait` der aktuelle Ort).
    pub place: PlaceId,
    /// Laufender Schritt, gezählt ab 0 über alle ausgeführten Schritte des
    /// Tasks (`Interact`, `GoTo`, `Wait`; auch in Untertasks).
    pub step: u16,
    pub phase: TaskPhase,
    /// Beginn des Tasks.
    pub started_at: SimTime,
    /// Erwartetes Ende des laufenden Schritts: Ankunft während der Reise,
    /// danach Ende der Interaktion, beim Warten das Zeitlimit.
    pub expected_end: SimTime,
    /// Reisezeit des laufenden Schritts bei Abfahrt.
    pub planned_route_ticks: u64,
    /// Personal am Ort des laufenden Schritts.
    pub is_staff: bool,
    /// Orte, die auf dieser Reise nicht betreten werden konnten. Sie bleiben
    /// für den Rest der Reise gemieden, damit Umwege nicht zwischen zwei
    /// geschlossenen Durchgangsorten hin und her pendeln.
    pub avoided: BTreeSet<PlaceId>,
    /// Rahmen: der Task selbst und darüber laufende Untertasks; der letzte
    /// ist der aktuelle.
    pub frames: Vec<TaskFrame>,
    /// Registrierte Kompensationen in Reihenfolge der Registrierung.
    pub compensations: Vec<RegisteredCompensation>,
    /// Ende der Höchstdauer (Abbruch „Zeitlimit überschritten“); `None` bei
    /// Ein-Schritt-Tasks.
    pub deadline: Option<SimTime>,
}

impl CurrentTask {
    pub fn is_travelling(&self) -> bool {
        matches!(self.phase, TaskPhase::Travelling { .. })
    }

    /// Unterwegs oder beim Warten: Die Ausführung (`advance_tasks`) ist am
    /// Zug, nicht die Aktionswahl.
    pub fn awaits_execution(&self) -> bool {
        !matches!(self.phase, TaskPhase::Interacting { .. })
    }

    pub fn object_id(&self) -> Option<ObjectId> {
        self.target.as_ref().and_then(StepTarget::object)
    }

    pub fn interaction_id(&self) -> Option<&str> {
        self.target.as_ref().map(|t| t.interaction_id.as_str())
    }

    pub fn slot(&self) -> Option<&str> {
        self.target.as_ref().map(|t| t.slot.as_str())
    }

    /// Bindings des aktuellen Rahmens.
    pub fn bindings(&self) -> Option<&BTreeMap<String, Binding>> {
        self.frames.last().map(|f| &f.bindings)
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        match &self.target {
            Some(t) => {
                h.write_u64(u64::from(t.object_id.raw()));
                h.write_str(&t.interaction_id);
                h.write_str(&t.slot);
                if let Some(item) = t.item {
                    crate::reservations::hash_item_target(item, h);
                }
            }
            None => {
                h.write_u64(u64::MAX);
                h.write_str("");
                h.write_str("");
            }
        }
        h.write_u64(u64::from(self.place.raw()));
        h.write_u64(u64::from(self.step));
        match &self.phase {
            TaskPhase::Travelling {
                next,
                leg_arrival,
                remaining,
            } => {
                h.write_u64(0);
                h.write_u64(u64::from(next.raw()));
                h.write_u64(leg_arrival.ticks());
                h.write_u64(remaining.len() as u64);
                for p in remaining {
                    h.write_u64(u64::from(p.raw()));
                }
            }
            TaskPhase::Interacting { ends_at } => {
                h.write_u64(1);
                h.write_u64(ends_at.ticks());
            }
            TaskPhase::Waiting { until } => {
                h.write_u64(2);
                h.write_u64(until.ticks());
            }
            TaskPhase::AwaitingPartners { until } => {
                h.write_u64(4);
                h.write_u64(until.ticks());
            }
            TaskPhase::Queued { queue, until } => {
                h.write_u64(3);
                h.write_u64(u64::from(queue.raw()));
                h.write_u64(until.ticks());
            }
        }
        h.write_u64(self.started_at.ticks());
        h.write_u64(self.expected_end.ticks());
        h.write_u64(self.planned_route_ticks);
        h.write_u64(u64::from(self.is_staff));
        h.write_u64(self.avoided.len() as u64);
        for p in &self.avoided {
            h.write_u64(u64::from(p.raw()));
        }
        // Task-Schicht (Notiz 0021).
        h.write_str(&self.task_id);
        h.write_u64(self.frames.len() as u64);
        for frame in &self.frames {
            frame.hash_into(h);
        }
        h.write_u64(self.compensations.len() as u64);
        for c in &self.compensations {
            c.hash_into(h);
        }
        match self.deadline {
            Some(d) => {
                h.write_u64(1);
                h.write_u64(d.ticks());
            }
            None => h.write_u64(0),
        }
    }
}

/// Dynamisch gesperrte Orte (z. B. abgeschlossene Türen). Gehört zum Zustand.
/// Einen Intent zum Auf- und Abschließen gibt es noch nicht; bis dahin setzen
/// nur Tests Sperren.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceLocks(pub BTreeSet<PlaceId>);

impl PlaceLocks {
    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.0.len() as u64);
        for p in &self.0 {
            h.write_u64(u64::from(p.raw()));
        }
    }
}

/// Grund eines Abbruchs. Varianten nur anhängen; jede hat eine feste
/// Hash-Kennung ([`Self::hash_tag`]), weil der Grund im Warenzustand steht
/// (Rückgaben je Grund, Issue #49). Die Sortierung folgt der Reihenfolge der
/// Varianten.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AbortReason {
    /// Kein Weg mehr zum Ziel (z. B. Tür verschlossen, Laden geschlossen).
    Unreachable,
    /// Der Slot war bei Ankunft belegt.
    SlotTaken,
    /// Der Interaktionsvertrag ist bei Ankunft nicht mehr erfüllt, oder kein
    /// Objekt bzw. keine Alternative passt.
    ContractFailed,
    /// Die Reservierung ist vor der Ankunft verfallen.
    ReservationExpired,
    /// Höchstdauer des Tasks oder Zeitlimit eines `Wait`-Schritts erreicht.
    TimeLimit,
    /// Das Zielobjekt ist inzwischen defekt (`broken`).
    ObjectBroken,
    /// Ein Ereignis höherer Priorität hat die laufende Interaktion
    /// unterbrochen (Issue #48).
    Interrupted,
    /// Die Ungeduldsgrenze in einer Warteschlange ist überschritten.
    Impatience,
    /// Ein Pflicht-Akteur einer Mehrpersonen-Interaktion fehlt: Die eigene
    /// Wartefrist ist abgelaufen, oder ein Mitakteur hat die laufende
    /// Interaktion abgebrochen.
    PartnerMissing,
    /// Die Haushaltskasse reicht für die getragene Ware nicht (mehr)
    /// (Issue #49).
    InsufficientFunds,
    /// Der Laden schließt (Issue #49): Ladenschluss und Vorabbruch nach der
    /// Uhr (Issue #51).
    ShopClosing,
    /// Der Auftrag dieses Handwerker-Tasks wurde storniert (Issue #54).
    OrderCancelled,
    /// Der angenommene Ruf „Kunde wartet“ hat sich erledigt, bevor er bedient
    /// wurde: Die Schlange ist leer (Issue #99, Notiz 0052).
    CallWithdrawn,
    /// Der Spieler hat abgebrochen oder den Raum verlassen (Notiz 0050).
    PlayerAborted,
    /// Der Spieler hat in der Schlange zu lange nichts getan (Notiz 0050).
    PlayerIdle,
    /// Der Haushalt verlässt das Viertel (Issue #55, `rent::move_out`).
    MovedOut,
    /// Der Gegenstand ist nicht mehr da, oder jemand anderes hebt ihn gerade
    /// auf (Issue #79).
    ItemGone,
}

impl AbortReason {
    /// Feste Hash-Kennung je Variante (nie `as u64`).
    pub const fn hash_tag(self) -> u64 {
        match self {
            AbortReason::Unreachable => 0,
            AbortReason::SlotTaken => 1,
            AbortReason::ContractFailed => 2,
            AbortReason::ReservationExpired => 3,
            AbortReason::TimeLimit => 4,
            AbortReason::ObjectBroken => 5,
            AbortReason::Interrupted => 6,
            AbortReason::Impatience => 7,
            AbortReason::PartnerMissing => 8,
            AbortReason::InsufficientFunds => 9,
            AbortReason::ShopClosing => 10,
            AbortReason::OrderCancelled => 11,
            AbortReason::CallWithdrawn => 12,
            AbortReason::PlayerAborted => 13,
            AbortReason::PlayerIdle => 14,
            AbortReason::MovedOut => 15,
            AbortReason::ItemGone => 16,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            AbortReason::Unreachable => "Ziel unerreichbar",
            AbortReason::SlotTaken => "Slot belegt",
            AbortReason::ContractFailed => "Bedingung nicht erfüllt",
            AbortReason::ReservationExpired => "Reservierung verfallen",
            AbortReason::TimeLimit => "Zeitlimit überschritten",
            AbortReason::ObjectBroken => "Objekt defekt geworden",
            AbortReason::Interrupted => "Unterbrochen",
            AbortReason::Impatience => "Ungeduld",
            AbortReason::PartnerMissing => "Mitakteur fehlt",
            AbortReason::InsufficientFunds => "Geld reicht nicht",
            AbortReason::ShopClosing => "Laden schließt",
            AbortReason::OrderCancelled => "Auftrag storniert",
            AbortReason::CallWithdrawn => "Ruf erledigt",
            AbortReason::PlayerAborted => "Vom Spieler abgebrochen",
            AbortReason::PlayerIdle => "Zu lange untätig",
            AbortReason::MovedOut => "Auszug",
            AbortReason::ItemGone => "Gegenstand nicht mehr da",
        }
    }

    /// Bekommt der Task nach einem Abbruch aus diesem Grund in dieser Phase
    /// den Malus ([`TaskPenalties`])? Nur wenn der Grund beim Task selbst
    /// liegt und fortbestehen kann (Entwurf #48, Abschnitt 4.4; ändert die
    /// Festlegung „Neuwahl mit Malus“ aus Notiz 0021 für diese Fälle):
    ///
    /// - `Interrupted`: nein. Der Task war in Ordnung; „Weitermachen“ muss
    ///   danach wählbar sein.
    /// - `PartnerMissing` in [`TaskPhase::AwaitingPartners`] (eigene
    ///   Wartefrist abgelaufen): ja, sonst wartet der Agent immer wieder
    ///   vergeblich am selben Slot.
    /// - `PartnerMissing` in einer anderen Phase (ein Mitakteur hat die
    ///   laufende Interaktion abgebrochen): nein, der Grund liegt beim
    ///   Partner.
    /// - `Impatience` und alle bisherigen Gründe: ja.
    /// - `OrderCancelled`: nein; der Auftrag ist weg, der Task ist ohne ihn
    ///   ohnehin kein Kandidat (Issue #54).
    /// - `InsufficientFunds`: ja; sonst stünde der Agent sofort wieder an
    ///   (Issue #49).
    /// - `ShopClosing`: nein, der Grund liegt beim Laden (Issue #49, #51).
    /// - `CallWithdrawn`: nein, die Kundschaft braucht ihn nicht mehr (Issue
    ///   #99).
    /// - `PlayerAborted`, `PlayerIdle`: nein, der Spieler wählt selbst.
    /// - `MovedOut`: nein, den Agenten gibt es gleich nicht mehr.
    /// - `ItemGone`: nein, der Grund liegt am Gegenstand; sonst wäre jedes
    ///   Aufheben zwei Stunden gesperrt (Issue #79).
    pub fn penalizes(self, phase: &TaskPhase) -> bool {
        match self {
            AbortReason::Interrupted
            | AbortReason::ShopClosing
            | AbortReason::OrderCancelled
            | AbortReason::CallWithdrawn
            | AbortReason::PlayerAborted
            | AbortReason::PlayerIdle
            | AbortReason::MovedOut
            | AbortReason::ItemGone => false,
            AbortReason::PartnerMissing => matches!(phase, TaskPhase::AwaitingPartners { .. }),
            AbortReason::Unreachable
            | AbortReason::SlotTaken
            | AbortReason::ContractFailed
            | AbortReason::ReservationExpired
            | AbortReason::TimeLimit
            | AbortReason::ObjectBroken
            | AbortReason::Impatience
            | AbortReason::InsufficientFunds => true,
        }
    }
}

/// Art eines [`TaskEvent`]s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskEventKind {
    /// Task gewählt und begonnen (Weg des ersten Schritts).
    Started {
        route_ticks: u64,
    },
    /// Ziel eines `Interact`-Schritts erreicht, Interaktion läuft bis `ends_at`.
    Arrived {
        ends_at: SimTime,
    },
    /// Task abgeschlossen (letzter Schritt beendet).
    Finished,
    Aborted(AbortReason),
    /// Schritt `TaskEvent::step` begonnen (mit seinem Weg).
    StepStarted {
        route_ticks: u64,
    },
    /// Schritt `TaskEvent::step` beendet.
    StepFinished,
    /// Kompensation nach einem Abbruch ausgeführt.
    CompensationRan {
        kind: CompensationKind,
        target: Binding,
        /// Schritt, der sie registriert hat.
        registered_at: u16,
    },
    /// In die Warteschlange `queue` eingereiht, auf Platz `position` (ab 0),
    /// mit geschätzter Wartezeit (Länge mal mittlere Bediendauer; Issue #48).
    QueueJoined {
        queue: ObjectId,
        position: u16,
        expected_wait_ticks: u64,
    },
    /// Warteschlange verlassen: bedient (`served`) oder vorher (Abbruch).
    QueueLeft {
        queue: ObjectId,
        served: bool,
    },
    /// Ein Ereignis der Art `kind` mit Priorität `priority` hat den Task
    /// unterbrochen; danach folgt `Aborted(Interrupted)` oder (Ladenschluss,
    /// Issue #51) `Aborted(ShopClosing)`.
    InterruptedBy {
        kind: EventKind,
        priority: u8,
    },
    /// Am Slot einer Mehrpersonen-Interaktion angekommen; die übrigen
    /// Akteure fehlen noch, gewartet wird höchstens bis `until`. Statt
    /// `Arrived`, das erst beim gemeinsamen Start folgt.
    AwaitingPartners {
        until: SimTime,
    },
    /// `TakeGoods`: Posten `item` unbezahlt in die Tasche genommen (Issue
    /// #49).
    GoodsTaken {
        item: ItemId,
        good: String,
    },
    /// `PayForGoods`: Ware je Warentyp (Stück) in einer Buchung über `amount`
    /// an den Betrieb `business` bezahlt (Issue #49).
    GoodsPaid {
        business: AccountId,
        goods: Vec<(String, u32)>,
        amount: Money,
    },
    /// Unbezahlte Ware zurück in die Auslage (Issue #49).
    GoodsReturned {
        item: ItemId,
        good: String,
        qty: u32,
        cause: ReturnCause,
    },
}

/// Ereignis eines Tasks (Grundlage für Monitor und Report).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskEvent {
    pub at: SimTime,
    pub agent: AgentId,
    /// Task-ID; bei Ein-Schritt-Tasks die Interaktions-ID.
    pub task_id: String,
    /// Schritt zum Zeitpunkt des Ereignisses.
    pub step: u16,
    /// Ziel des laufenden `Interact`-Schritts, sonst `None`.
    pub object_id: Option<ObjectId>,
    pub interaction_id: Option<String>,
    pub kind: TaskEventKind,
}

/// Ringpuffer der Task-Ereignisse. Debug-Daten: nicht im Hash, nicht im
/// Speicherstand. Abnehmer leeren ihn mit `SimWorld::drain_task_events`.
#[derive(Resource, Debug, Default)]
pub struct TaskEvents {
    events: VecDeque<TaskEvent>,
}

impl TaskEvents {
    pub fn push(&mut self, event: TaskEvent) {
        if self.events.len() == TASK_EVENT_CAPACITY {
            self.events.pop_front();
        }
        self.events.push_back(event);
    }

    pub fn iter(&self) -> impl Iterator<Item = &TaskEvent> {
        self.events.iter()
    }

    pub fn drain(&mut self) -> Vec<TaskEvent> {
        self.events.drain(..).collect()
    }
}

pub(crate) fn emit(world: &mut World, agent: AgentId, task: &CurrentTask, kind: TaskEventKind) {
    let at = world.resource::<Clock>().now;
    crate::player::note_task_event(world, agent, task, &kind);
    world.resource_mut::<TaskEvents>().push(TaskEvent {
        at,
        agent,
        task_id: task.task_id.clone(),
        step: task.step,
        object_id: task.object_id(),
        interaction_id: task.interaction_id().map(str::to_owned),
        kind,
    });
}

pub(crate) fn schedule_wake(world: &mut World, id: AgentId, entity: Entity, at: SimTime) {
    if let Some(mut lod) = world.get_mut::<SimLod>(entity) {
        lod.next_wake = at;
    }
    world.resource_mut::<WakeQueue>().schedule(id, at);
}

/// Die laufende Interaktion endet früher als geplant (Weckreiz nach einer
/// Ratenänderung, `objects::rewake_after_rate_change`): Task und Weckzeit
/// folgen dem neuen Ende.
pub(crate) fn reschedule_interaction_end(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    ends_at: SimTime,
) {
    if let Some(mut task) = world.get_mut::<CurrentTask>(entity)
        && matches!(task.phase, TaskPhase::Interacting { .. })
    {
        task.phase = TaskPhase::Interacting { ends_at };
        task.expected_end = ends_at;
    }
    let now = world.resource::<Clock>().now;
    let wake = interaction_wake(world.get::<CurrentTask>(entity), ends_at, now);
    schedule_wake(world, id, entity, wake);
}

/// Weckzeit während einer Interaktion: nach ihrem Ende, spätestens zur
/// Höchstdauer des Tasks (Ein-Schritt-Tasks haben keine).
pub(crate) fn interaction_wake(
    task: Option<&CurrentTask>,
    ends_at: SimTime,
    now: SimTime,
) -> SimTime {
    let wake = (ends_at + 1).max(now + 1);
    match task.and_then(|t| t.deadline).filter(|&d| d > now) {
        Some(deadline) => wake.min(deadline),
        None => wake,
    }
}

/// `at`, aber nicht später als die Höchstdauer des Tasks.
fn capped(task: &CurrentTask, at: SimTime) -> SimTime {
    task.deadline.map_or(at, |d| at.min(d))
}

/// Was ein neuer Task braucht (aus dem gewählten Kandidaten).
pub(crate) struct TaskChoice {
    pub task_id: String,
    /// Bindings zum Start (`bind_at_start`, bei Ein-Schritt-Tasks das Objekt).
    pub bindings: BTreeMap<String, Binding>,
    /// Ziel des ersten Schritts aus der Bewertung, wenn dieser ein `Interact`
    /// an einem gebundenen Ort ist. Es ist der Slot, um den in der
    /// Aktionswahl konkurriert wurde; die Ausführung sucht ihn nicht neu.
    pub first_target: Option<StepTarget>,
}

/// Ergebnis von [`begin_task`].
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum BeginOutcome {
    /// Interaktion läuft bis `ends_at` (Ziel im aktuellen Raum).
    Interacting { ends_at: SimTime },
    /// Unterwegs; erste Ankunft bei `leg_arrival`, Ziel bei `arrival`.
    Travelling {
        leg_arrival: SimTime,
        arrival: SimTime,
    },
    /// Wartet (`Wait`) höchstens bis `until`.
    Waiting { until: SimTime },
    /// Alle Schritte waren sofort erledigt.
    Finished,
    /// Nach sofort erledigten Schritten abgebrochen.
    Aborted(AbortReason),
    /// Slot belegt oder von einem anderen Agenten reserviert, oder der erste
    /// Schritt passt nicht mehr.
    SlotTaken,
    /// Kein Weg zum Ziel (sollte die Bewertung bereits ausgeschlossen haben).
    Unreachable,
    /// Am Slot einer Mehrpersonen-Interaktion (Ziel im aktuellen Raum); die
    /// übrigen Akteure fehlen, gewartet wird höchstens bis `until`.
    AwaitingPartners { until: SimTime },
    /// In eine Warteschlange am aktuellen Ort eingereiht (Ungeduldsgrenze
    /// `until`).
    Queued { until: SimTime },
}

/// Beginnt einen gewählten Task mit seinem ersten Schritt und plant die
/// nächste Weckung. Scheitert schon der erste Schritt, gilt der Task als nicht
/// begonnen: kein Ereignis, kein Malus.
pub(crate) fn begin_task(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    choice: TaskChoice,
    access: &AccessContext,
) -> BeginOutcome {
    let now = world.resource::<Clock>().now;
    let deadline = task_spec(world, &choice.task_id)
        .and_then(|spec| spec.max_ticks)
        .map(|max| now + max);
    let here = world.get::<Location>(entity).map(|l| l.place);
    let task = CurrentTask {
        task_id: choice.task_id.clone(),
        target: None,
        place: here.unwrap_or(PlaceId(u32::MAX)),
        step: 0,
        phase: TaskPhase::Interacting { ends_at: now },
        started_at: now,
        expected_end: now,
        planned_route_ticks: 0,
        is_staff: false,
        avoided: BTreeSet::new(),
        frames: vec![TaskFrame::new(choice.task_id, choice.bindings)],
        compensations: Vec::new(),
        deadline,
    };
    match run_steps(
        world,
        id,
        entity,
        task,
        choice.first_target,
        false,
        access,
        None,
    ) {
        StepRun::Interacting { ends_at } => BeginOutcome::Interacting { ends_at },
        StepRun::Travelling {
            leg_arrival,
            arrival,
        } => BeginOutcome::Travelling {
            leg_arrival,
            arrival,
        },
        StepRun::Waiting { until } => BeginOutcome::Waiting { until },
        StepRun::AwaitingPartners { until } => BeginOutcome::AwaitingPartners { until },
        StepRun::Queued { until } => BeginOutcome::Queued { until },
        StepRun::Finished => BeginOutcome::Finished,
        StepRun::Aborted(reason) => BeginOutcome::Aborted(reason),
        StepRun::NotBegun(AbortReason::Unreachable) => BeginOutcome::Unreachable,
        StepRun::NotBegun(_) => BeginOutcome::SlotTaken,
    }
}

/// Ergebnis von [`run_steps`].
enum StepRun {
    Interacting {
        ends_at: SimTime,
    },
    Travelling {
        leg_arrival: SimTime,
        arrival: SimTime,
    },
    Waiting {
        until: SimTime,
    },
    AwaitingPartners {
        until: SimTime,
    },
    Queued {
        until: SimTime,
    },
    Finished,
    Aborted(AbortReason),
    /// Der erste Schritt ist gescheitert, bevor der Task begonnen hat.
    NotBegun(AbortReason),
}

/// Geht durch `FirstOf`, `WeightedOf` und `SubTask` bis zum nächsten
/// ausführbaren Schritt (`Interact`, `GoTo`, `Wait`, `Queue`). Beendete Rahmen
/// werden entfernt; `Ok(None)`, wenn der Task fertig ist.
fn descend(
    world: &World,
    entity: Entity,
    task: &mut CurrentTask,
    access: &AccessContext,
) -> Result<Option<StepDef>, AbortReason> {
    loop {
        let Some(frame) = task.frames.last() else {
            return Ok(None);
        };
        let spec = task_spec(world, &frame.task_id).ok_or(AbortReason::ContractFailed)?;
        let Some(mut step) = spec.def.steps.get(usize::from(frame.index)) else {
            task.frames.pop();
            if let Some(parent) = task.frames.last_mut() {
                parent.index += 1;
                parent.alternatives.clear();
            }
            continue;
        };
        for &alt in &frame.alternatives {
            step = step
                .alternatives()
                .and_then(|alternatives| alternatives.get(usize::from(alt)))
                .ok_or(AbortReason::ContractFailed)?;
        }
        match step {
            StepDef::FirstOf(alternatives)
            | StepDef::WeightedOf {
                steps: alternatives,
                ..
            } => {
                let frame = task.frames.last().expect("Rahmen vorhanden");
                let mut startable = alternatives
                    .iter()
                    .enumerate()
                    .filter(|(_, alt)| applicable(world, entity, frame, alt, access))
                    .map(|(i, _)| i);
                let chosen = if let StepDef::WeightedOf { rule, .. } = step {
                    choice::choose(world, entity, task, rule, &startable.collect::<Vec<_>>())
                } else {
                    startable.next()
                }
                .ok_or(AbortReason::ContractFailed)?;
                task.frames
                    .last_mut()
                    .expect("Rahmen vorhanden")
                    .alternatives
                    .push(chosen as u16);
            }
            StepDef::SubTask { task: sub, pass } => {
                let frame = task.frames.last().expect("Rahmen vorhanden");
                let bindings = subtask_bindings(world, entity, frame, sub, pass, access)
                    .ok_or(AbortReason::ContractFailed)?;
                task.frames.push(TaskFrame::new(sub.clone(), bindings));
            }
            leaf => return Ok(Some(leaf.clone())),
        }
    }
}

/// Bindings eines Untertasks: übergebene Werte plus seine eigenen
/// `bind_at_start`, aufgelöst vom aktuellen Ort. `None`, wenn etwas fehlt oder
/// seine Bedingungen nicht gelten (Öffnung und Personal jetzt).
fn subtask_bindings(
    world: &World,
    entity: Entity,
    frame: &TaskFrame,
    sub: &str,
    pass: &BTreeMap<String, String>,
    access: &AccessContext,
) -> Option<BTreeMap<String, Binding>> {
    let spec = task_spec(world, sub)?;
    if !task_conditions_hold_in_world(world, entity, &spec.def.conditions) {
        return None;
    }
    let mut bindings = BTreeMap::new();
    for (name, reference) in pass {
        bindings.insert(name.clone(), frame.resolve(reference)?);
    }
    let here = world.get::<Location>(entity)?.place;
    for (name, source) in &spec.def.bind_at_start {
        let value = resolve_binding_source_in_world(world, entity, source, here, access)?;
        bindings.insert(name.clone(), value);
    }
    // Öffnung und Personal brauchen die Bindings (Issue #49, Entwurf 6.4).
    shop_conditions_hold_in_world(world, entity, &spec.def.conditions, &bindings, access)
        .then_some(bindings)
}

/// Ist eine Alternative von `FirstOf` jetzt ausführbar? Zugang zählt wie in
/// der Schätzung (`ai::estimate_step`) bei Ankunft
/// ([`PlaceIndex::route_ticks_on_arrival`]), damit Bewertung und Ausführung
/// dieselbe Alternative wählen. `Interact`: Ziel gefunden, erreichbar, bei
/// Ankunft zugänglich und Vertrag erfüllt; `GoTo`: Ort erreichbar und bei
/// Ankunft zugänglich; `Wait`: immer; `Queue`: Schlange erreichbar, bei
/// Ankunft zugänglich und nicht voll; `SubTask`: Bindings und Bedingungen
/// erfüllt und sein erster Schritt ausführbar. Nur die Schätzung prüft
/// Wecker und Weckreiz sowie die späteren Schritte eines Untertasks
/// (Notiz 0021).
fn applicable(
    world: &World,
    entity: Entity,
    frame: &TaskFrame,
    step: &StepDef,
    access: &AccessContext,
) -> bool {
    let Some(here) = world.get::<Location>(entity).map(|l| l.place) else {
        return false;
    };
    let now = world.resource::<Clock>().now;
    let places = world.resource::<PlaceIndex>();
    let reachable = |place: PlaceId| {
        places
            .route_ticks_on_arrival(here, place, now, access)
            .is_some()
    };
    match step {
        StepDef::Interact {
            id, tag, at, item, ..
        } => resolve_target(world, entity, frame, id, tag, at, item, here, access).is_ok_and(
            |(target, place)| {
                reachable(place)
                    && frame_actor(world, entity, frame).is_some_and(|actor| {
                        if target.item.is_some() {
                            return item_actions::startable(world, &target, place, &actor.view());
                        }
                        target_startable(
                            world,
                            &target,
                            agent_is_staff_at(world, entity, place),
                            &actor.view(),
                        )
                    })
            },
        ),
        StepDef::GoTo(target) => frame
            .resolve(target)
            .and_then(|b| binding_place(world, b))
            .is_some_and(reachable),
        StepDef::Wait { .. } => true,
        StepDef::SubTask { task, pass } => {
            subtask_bindings(world, entity, frame, task, pass, access).is_some_and(|bindings| {
                let sub = TaskFrame::new(task.clone(), bindings);
                task_spec(world, task)
                    .and_then(|spec| spec.def.steps.first().cloned())
                    .is_some_and(|first| applicable(world, entity, &sub, &first, access))
            })
        }
        // Auch `WeightedOf` würfelt hier nicht.
        StepDef::FirstOf(alternatives)
        | StepDef::WeightedOf {
            steps: alternatives,
            ..
        } => alternatives
            .iter()
            .any(|alt| applicable(world, entity, frame, alt, access)),
        // Schlange erreichbar, bei Ankunft zugänglich und nicht voll.
        StepDef::Queue { at, serves, .. } => frame
            .resolve(at)
            .and_then(|b| {
                select_queue(
                    world,
                    here,
                    now,
                    b,
                    serves,
                    &Routes::direct(world.resource::<PlaceIndex>(), access),
                )
            })
            .is_some_and(|(queue, ..)| !is_full(world, queue)),
        // Auftrag (Issue #54, Entwurf 7.1): Objekt-Binding, Haushaltskasse
        // und schon beauftragt oder kaputt mit Betrieb und Preis.
        StepDef::Order { at, .. } => match frame.resolve(at) {
            Some(Binding::Object(object)) => crate::craft::order_applicable(world, entity, object),
            _ => false,
        },
    }
}

/// Ziel eines `Interact`-Schritts: am gebundenen Objekt oder Gegenstand (nie
/// neu gesucht) oder per Objektwahl in der Einheit des gebundenen Orts. Mit
/// `item` der Behälter `at` für diesen Gegenstand oder der nächste passende in
/// der Einheit von `at` (Issue #79). Ist ein Gegenstand weg, heißt der Grund
/// `ItemGone`, sonst `ContractFailed`.
#[allow(clippy::too_many_arguments)]
fn resolve_target(
    world: &World,
    entity: Entity,
    frame: &TaskFrame,
    id: &Option<String>,
    tag: &Option<String>,
    at: &str,
    item: &Option<String>,
    here: PlaceId,
    access: &AccessContext,
) -> Result<(StepTarget, PlaceId), AbortReason> {
    let matcher = InteractionMatch::of(id, tag).ok_or(AbortReason::ContractFailed)?;
    let bound = frame.resolve(at).ok_or(AbortReason::ContractFailed)?;
    let at_item = |item, container| {
        item_actions::target_at_item(world, entity, item, matcher, container)
            .map_err(|err| start_failure(&err))
    };
    if let Some(item) = item {
        let Some(Binding::Item(item)) = frame.resolve(item) else {
            return Err(AbortReason::ContractFailed);
        };
        let container = match bound {
            Binding::Object(object) => Some(object),
            Binding::Place(place) => {
                let interaction = item_actions::interaction_at_item(world, matcher, true);
                let actor = frame_actor(world, entity, frame);
                let (interaction, actor) =
                    interaction.zip(actor).ok_or(AbortReason::ContractFailed)?;
                let found = ItemTarget::in_world(world, actor.agent, item)
                    .map_err(|err| start_failure(&InteractionError::Goods(err)))?;
                item_actions::select_container(
                    world,
                    interaction,
                    &actor.view(),
                    &found,
                    here,
                    world.resource::<Clock>().now,
                    place,
                    &Routes::direct(world.resource::<PlaceIndex>(), access),
                )
            }
            Binding::Item(_) => None,
        };
        return at_item(item, Some(container.ok_or(AbortReason::ContractFailed)?));
    }
    if let Binding::Item(item) = bound {
        return at_item(item, None);
    }
    resolve_object(world, entity, frame, bound, matcher, here, access)
        .ok_or(AbortReason::ContractFailed)
}

/// [`resolve_target`] für ein Objekt: das gebundene oder das gewählte.
fn resolve_object(
    world: &World,
    entity: Entity,
    frame: &TaskFrame,
    bound: Binding,
    matcher: InteractionMatch,
    here: PlaceId,
    access: &AccessContext,
) -> Option<(StepTarget, PlaceId)> {
    match bound {
        Binding::Object(object) => {
            let place = binding_place(world, Binding::Object(object))?;
            let side = ActorSide::Auto {
                is_staff: agent_is_staff_at(world, entity, place),
            };
            target_at_object(world, object, matcher, side)
        }
        Binding::Item(_) => None,
        Binding::Place(place) => {
            let actor = frame_actor(world, entity, frame)?;
            let now = world.resource::<Clock>().now;
            let staff = |p: PlaceId| agent_is_staff_at(world, entity, p);
            select_object(
                world,
                actor.agent,
                here,
                now,
                place,
                matcher,
                &Routes::direct(world.resource::<PlaceIndex>(), access),
                &staff,
                &actor.view(),
            )
            .filter(|s| s.free_at.is_none())
            .map(|s| (s.target, s.place))
        }
    }
}

/// Warensicht des Agenten aus der Welt für einen Schritt im Rahmen `frame`
/// (Entwurf 3.2): Kasse, Haushalt und echte Tasche. `from_task` kommt aus
/// den Waren-Bindings (`Binding::Item`) des übergebenen Rahmens, nicht aus
/// dem `CurrentTask` der Welt, der hier veraltet sein kann.
fn frame_actor(world: &World, entity: Entity, frame: &TaskFrame) -> Option<ActorInWorld> {
    let items: Vec<ItemId> = frame.items().collect();
    ActorInWorld::of(world, entity, &items)
}

/// Grund, wenn der Start einer Interaktion am Ziel scheitert.
pub(crate) fn start_failure(err: &InteractionError) -> AbortReason {
    match err {
        InteractionError::SlotOccupied { .. } | InteractionError::SlotReserved { .. } => {
            AbortReason::SlotTaken
        }
        InteractionError::ConditionFailed(Condition::NotObjectFlag(flag))
            if flag == BROKEN_FLAG =>
        {
            AbortReason::ObjectBroken
        }
        // Issue #49: Die Kasse deckt den Preis nicht (mehr).
        InteractionError::ConditionFailed(
            Condition::MoneyCoversGoods | Condition::MoneyAtLeast(_),
        ) => AbortReason::InsufficientFunds,
        InteractionError::Goods(GoodsError::ItemGone) | InteractionError::ItemReserved { .. } => {
            AbortReason::ItemGone
        }
        _ => AbortReason::ContractFailed,
    }
}

/// Führt Schritte aus, bis einer Zeit braucht (Reise, Interaktion, Warten,
/// Warteschlange), der Task endet oder abbricht. `begun` ist `false` nur beim
/// allerersten Schritt: Scheitert er, gilt der Task als nicht begonnen.
///
/// `admitted` ist das Durchgangsrecht nach einer Warteschlange (Issue #48):
/// Löst der nächste Schritt als `Interact` auf dasselbe Objekt und dieselbe
/// Interaktion auf, nimmt er genau dieses Ziel (Kundenseite) und startet ohne
/// die Prüfung „Vordrängeln“. Jeder andere Schritt verwirft es.
#[allow(clippy::too_many_arguments)]
fn run_steps(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    mut task: CurrentTask,
    mut first_target: Option<StepTarget>,
    mut begun: bool,
    access: &AccessContext,
    mut admitted: Option<StepTarget>,
) -> StepRun {
    let now = world.resource::<Clock>().now;
    if begun {
        // Schrittwechsel eines laufenden Tasks (Issue #48): Eingereihte
        // Ereignisse werden neu gegen die Unterbrechbarkeit geprüft.
        events::step_changing(world, entity);
    }
    loop {
        let step = match descend(world, entity, &mut task, access) {
            Ok(Some(step)) => step,
            // Fertig, auch wenn der letzte Schritt genau zur Höchstdauer endet.
            Ok(None) => {
                finish_task(world, id, entity, &task, now);
                return StepRun::Finished;
            }
            Err(reason) => return fail(world, id, entity, &task, reason, begun),
        };
        // Höchstdauer erreicht und noch ein Schritt offen.
        if begun && task.deadline.is_some_and(|d| now >= d) {
            abort_task(world, id, entity, &task, AbortReason::TimeLimit);
            return StepRun::Aborted(AbortReason::TimeLimit);
        }
        if begun {
            task.step += 1;
        }
        let here = world.get::<Location>(entity).map(|l| l.place);
        let frame = task.frames.last().expect("Rahmen vorhanden").clone();
        task.avoided.clear();
        let admitted_now = admitted.take();
        // Vorabbruch nach der Uhr (Issue #51, Entwurf 7.3, W2, M5): Steht der
        // Agent als Kundschaft in einem Betrieb, in dem jetzt nichts Neues
        // mehr beginnen darf, bricht ein Schritt mit Ziel in derselben
        // Einheit mit „Laden schließt“ ab (ohne Malus), bevor ein Ziel
        // gesucht wird. Ausgenommen ist der Schritt mit Durchgangsrecht aus
        // der Schlange (Bedienung nach Schluss); `shop.leave` führt hinaus.
        // Personal auf Kundenbesuch im eigenen Betrieb gilt dabei als
        // Kundschaft (Issue #65, Notiz 0030).
        if let Some(here) = here
            && (crate::business::closed_for_customer(world, entity, here, now)
                || crate::business::staff_visit_closed(world, entity, &task, here, now))
            && step_place(world, &frame, &step, admitted_now.as_ref())
                .is_some_and(|p| crate::business::same_business_unit(world, here, p))
        {
            return fail(world, id, entity, &task, AbortReason::ShopClosing, begun);
        }
        match &step {
            StepDef::Interact {
                id: iid,
                tag,
                at,
                item,
                ..
            } => {
                let admitted_now = admitted_now.filter(|t| admits(world, &frame, iid, tag, at, t));
                let from_queue = admitted_now.is_some();
                let first = first_target.take();
                let resolved = match (admitted_now, first, here) {
                    // Durchgangsrecht aus der Warteschlange: genau dieses Ziel.
                    (Some(target), ..) => binding_place(world, Binding::Object(target.object_id))
                        .map(|p| (target, p))
                        .ok_or(AbortReason::ContractFailed),
                    // Nur der erste Schritt auf oberster Ebene nutzt das Ziel
                    // aus der Bewertung (Notiz 0021).
                    (None, Some(target), _)
                        if !begun
                            && task.frames.len() == 1
                            && frame.index == 0
                            && frame.alternatives.is_empty() =>
                    {
                        // Ein Gegenstand kann seit der Bewertung in diesem
                        // Tick verschwunden oder in fremder Hand sein.
                        item_actions::target_place(world, id, &target)
                            .map(|p| (target, p))
                            .map_err(|err| start_failure(&err))
                    }
                    (None, _, Some(here)) => {
                        resolve_target(world, entity, &frame, iid, tag, at, item, here, access)
                    }
                    (None, _, None) => Err(AbortReason::ContractFailed),
                };
                let (target, place) = match resolved {
                    Ok(resolved) => resolved,
                    Err(reason) => return fail(world, id, entity, &task, reason, begun),
                };
                task.is_staff = agent_is_staff_at(world, entity, place);
                task.place = place;
                task.target = Some(target);
                if here == Some(place) {
                    let started = start_at_target(world, entity, &task, from_queue);
                    if let (Ok(_), Some(target)) = (&started, &task.target) {
                        // Ziel im selben Raum: Die Simulation beginnt sofort,
                        // der Körper in LOD 0 geht hin (Issue #119), auch zu
                        // einem losen Gegenstand (Notiz 0092).
                        match target.item {
                            Some(item) => crate::nav::walk_to_item(world, id, entity, item),
                            None => {
                                let (object, slot) = (target.object_id, &target.slot);
                                crate::nav::walk_to_slot(world, id, entity, object, slot);
                            }
                        }
                    }
                    match started {
                        Ok(JoinOutcome::Waiting) => {
                            task.planned_route_ticks = 0;
                            if !begun {
                                emit(world, id, &task, TaskEventKind::Started { route_ticks: 0 });
                            }
                            emit(
                                world,
                                id,
                                &task,
                                TaskEventKind::StepStarted { route_ticks: 0 },
                            );
                            let until = await_partners(world, id, entity, task);
                            return StepRun::AwaitingPartners { until };
                        }
                        Ok(JoinOutcome::Started(ends_at)) => {
                            remember_place(world, entity, &task);
                            task.phase = TaskPhase::Interacting { ends_at };
                            task.expected_end = ends_at;
                            task.planned_route_ticks = 0;
                            if !begun {
                                emit(world, id, &task, TaskEventKind::Started { route_ticks: 0 });
                            }
                            emit(
                                world,
                                id,
                                &task,
                                TaskEventKind::StepStarted { route_ticks: 0 },
                            );
                            emit(world, id, &task, TaskEventKind::Arrived { ends_at });
                            let wake = interaction_wake(Some(&task), ends_at, now);
                            world.entity_mut(entity).insert(task);
                            schedule_wake(world, id, entity, wake);
                            return StepRun::Interacting { ends_at };
                        }
                        Err(err) => {
                            let reason = start_failure(&err);
                            // Beim ersten Schritt zählt jeder gescheiterte
                            // Start als „Slot belegt“ (wie vor Notiz 0021).
                            return fail(world, id, entity, &task, reason, begun);
                        }
                    }
                }
                return depart(world, id, entity, task, here, place, true, begun, access);
            }
            StepDef::GoTo(target) => {
                let Some(place) = frame.resolve(target).and_then(|b| binding_place(world, b))
                else {
                    return fail(world, id, entity, &task, AbortReason::ContractFailed, begun);
                };
                task.target = None;
                task.place = place;
                task.is_staff = agent_is_staff_at(world, entity, place);
                if here == Some(place) {
                    task.planned_route_ticks = 0;
                    task.expected_end = now;
                    if !begun {
                        emit(world, id, &task, TaskEventKind::Started { route_ticks: 0 });
                        begun = true;
                    }
                    emit(
                        world,
                        id,
                        &task,
                        TaskEventKind::StepStarted { route_ticks: 0 },
                    );
                    complete_step(world, id, &mut task, &step, StepOutcome::default());
                    continue;
                }
                return depart(world, id, entity, task, here, place, false, begun, access);
            }
            StepDef::Wait { until, timeout } => {
                task.target = None;
                if let Some(here) = here {
                    task.place = here;
                }
                task.planned_route_ticks = 0;
                if !begun {
                    emit(world, id, &task, TaskEventKind::Started { route_ticks: 0 });
                    begun = true;
                }
                emit(
                    world,
                    id,
                    &task,
                    TaskEventKind::StepStarted { route_ticks: 0 },
                );
                if wait_condition_holds(world, &frame.bindings, until) {
                    task.expected_end = now;
                    complete_step(world, id, &mut task, &step, StepOutcome::default());
                    continue;
                }
                let until = now + timeout.to_ticks();
                task.phase = TaskPhase::Waiting { until };
                task.expected_end = until;
                let wake = capped(&task, next_poll(now).min(until));
                world.entity_mut(entity).insert(task);
                schedule_wake(world, id, entity, wake);
                return StepRun::Waiting { until };
            }
            StepDef::Queue { at, serves, .. } => {
                // Schlange bestimmen; ohne erreichbare Schlange oder bei
                // voller Schlange scheitert der Schritt wie ein unerfüllter
                // Vertrag (vor dem Beginn des Tasks: nicht begonnen).
                let selected = here.zip(frame.resolve(at)).and_then(|(here, binding)| {
                    select_queue(
                        world,
                        here,
                        now,
                        binding,
                        serves,
                        &Routes::direct(world.resource::<PlaceIndex>(), access),
                    )
                });
                let Some((queue, place, _)) = selected.filter(|(q, ..)| !is_full(world, *q)) else {
                    return fail(world, id, entity, &task, AbortReason::ContractFailed, begun);
                };
                task.target = None;
                task.place = place;
                task.is_staff = agent_is_staff_at(world, entity, place);
                if here == Some(place) {
                    task.planned_route_ticks = 0;
                    if !begun {
                        emit(world, id, &task, TaskEventKind::Started { route_ticks: 0 });
                    }
                    emit(
                        world,
                        id,
                        &task,
                        TaskEventKind::StepStarted { route_ticks: 0 },
                    );
                    return enqueue(world, id, entity, task, queue, place, serves);
                }
                // Hinreisen ohne Reservierung (wie `GoTo`); eingereiht wird
                // bei Ankunft (`arrive_at`).
                return depart(world, id, entity, task, here, place, false, begun, access);
            }
            StepDef::Order { at, compensate } => {
                // Auftrag vergeben (Issue #54, Entwurf 7.1): ohne Dauer und
                // ohne Weg, der Auftraggeber „ruft an“. Danach im selben Tick
                // weiter, meist mit dem `Wait` auf das Ergebnis.
                let Some(Binding::Object(object)) = frame.resolve(at) else {
                    return fail(world, id, entity, &task, AbortReason::ContractFailed, begun);
                };
                // Ohne Haushaltskasse kein Zahler (Kritik 1 M10).
                let Some(payer) = crate::economy::household_account(world, entity) else {
                    return fail(world, id, entity, &task, AbortReason::ContractFailed, begun);
                };
                let request = crate::craft::OrderRequest {
                    object,
                    payer,
                    origin: crate::craft::JobOrigin::Task(id),
                    defect: None,
                };
                let registered = match crate::craft::place_order(world, request, now) {
                    Ok(_) => compensate.as_ref().map(|c| RegisteredCompensation {
                        kind: CompensationKind::of(c),
                        target: Binding::Object(object),
                        step: task.step,
                        discharged: false,
                    }),
                    // Schon beauftragt (etwa vom Eigentümer): nur warten. Einen
                    // fremden Auftrag storniert kein Task.
                    Err(crate::craft::OrderError::AlreadyOrdered) => None,
                    Err(crate::craft::OrderError::InsufficientFunds) => {
                        return fail(
                            world,
                            id,
                            entity,
                            &task,
                            AbortReason::InsufficientFunds,
                            begun,
                        );
                    }
                    Err(_) => {
                        return fail(world, id, entity, &task, AbortReason::ContractFailed, begun);
                    }
                };
                task.target = None;
                if let Some(here) = here {
                    task.place = here;
                }
                task.planned_route_ticks = 0;
                task.expected_end = now;
                if !begun {
                    emit(world, id, &task, TaskEventKind::Started { route_ticks: 0 });
                    begun = true;
                }
                emit(
                    world,
                    id,
                    &task,
                    TaskEventKind::StepStarted { route_ticks: 0 },
                );
                task.compensations.extend(registered);
                complete_step(world, id, &mut task, &step, StepOutcome::default());
                continue;
            }
            StepDef::FirstOf(_) | StepDef::WeightedOf { .. } | StepDef::SubTask { .. } => {
                unreachable!("`descend` liefert nur ausführbare Schritte")
            }
        }
    }
}

/// Ort, zu dem ein Schritt führt, ohne Objektwahl (für den Vorabbruch nach
/// der Uhr, Issue #51): `Interact` und `Queue` am gebundenen Ort oder
/// Objekt oder beim gebundenen Gegenstand, `GoTo` am Ziel. `None` für `Wait`
/// und für den `Interact`-Schritt, der das Durchgangsrecht aus der Schlange
/// nutzt.
fn step_place(
    world: &World,
    frame: &TaskFrame,
    step: &StepDef,
    admitted: Option<&StepTarget>,
) -> Option<PlaceId> {
    let at = match step {
        StepDef::Interact {
            id: iid, tag, at, ..
        } => {
            if admitted.is_some_and(|t| admits(world, frame, iid, tag, at, t)) {
                return None;
            }
            at
        }
        StepDef::GoTo(target) => target,
        StepDef::Queue { at, .. } => at,
        StepDef::Wait { .. }
        | StepDef::FirstOf(_)
        | StepDef::WeightedOf { .. }
        | StepDef::SubTask { .. }
        | StepDef::Order { .. } => return None,
    };
    binding_place(world, frame.resolve(at)?)
}

/// Bricht ab (`begun`) oder verwirft den nicht begonnenen Task.
fn fail(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    task: &CurrentTask,
    reason: AbortReason,
    begun: bool,
) -> StepRun {
    if begun {
        abort_task(world, id, entity, task, reason);
        StepRun::Aborted(reason)
    } else {
        let now = world.resource::<Clock>().now;
        drop_task(world, id, entity);
        schedule_wake(world, id, entity, now + 1);
        StepRun::NotBegun(reason)
    }
}

/// Bricht zum Ort `place` auf: Weg, erste Kante und bei `reserve` die
/// Reservierung des Ziels vor dem Losgehen ([`ReservationKey::of`]). Hebt
/// jemand anderes den Gegenstand auf oder sammelt ihn ein, ist er weg
/// (`ItemGone`).
#[allow(clippy::too_many_arguments)]
fn depart(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    mut task: CurrentTask,
    here: Option<PlaceId>,
    place: PlaceId,
    reserve: bool,
    begun: bool,
    access: &AccessContext,
) -> StepRun {
    let now = world.resource::<Clock>().now;
    let places = world.resource::<PlaceIndex>();
    let Some(route) = here.and_then(|h| places.route(h, place, access)) else {
        return fail(world, id, entity, &task, AbortReason::Unreachable, begun);
    };
    let Some((next, leg_ticks, remaining)) = first_leg(places, &route.places, access) else {
        return fail(world, id, entity, &task, AbortReason::Unreachable, begun);
    };
    let leg_arrival = now + leg_ticks.max(1);
    let arrival = now + route.cost_ticks.max(1);
    if reserve {
        let target = task.target.as_ref().expect("Interact hat ein Ziel");
        if let Some(key) = ReservationKey::of(world, target) {
            let (taken, claimed) = match key {
                ReservationKey::Slot(_) => (AbortReason::SlotTaken, false),
                ReservationKey::Item(item) => {
                    let by = crate::item_actions::locked_by(world, item);
                    (AbortReason::ItemGone, by.is_some_and(|by| by != id))
                }
            };
            let object = key.object();
            if claimed
                || world
                    .resource_mut::<Reservations>()
                    .reserve(id, key, arrival)
                    .is_err()
            {
                return fail(world, id, entity, &task, taken, begun);
            }
            if let Some(object) = object {
                touch_object(world, object);
            }
        }
    }
    task.phase = TaskPhase::Travelling {
        next,
        leg_arrival,
        remaining,
    };
    task.expected_end = arrival;
    task.planned_route_ticks = route.cost_ticks;
    if !begun {
        emit(
            world,
            id,
            &task,
            TaskEventKind::Started {
                route_ticks: route.cost_ticks,
            },
        );
    }
    emit(
        world,
        id,
        &task,
        TaskEventKind::StepStarted {
            route_ticks: route.cost_ticks,
        },
    );
    let wake = capped(&task, leg_arrival);
    world.entity_mut(entity).insert(task);
    // Neue Kante, auch für den Körper in LOD 0 (Issue #119); die zweite und
    // letzte Stelle ist `continue_from`.
    if let Some(here) = here {
        crate::nav::start_edge(world, id, entity, here);
    }
    schedule_wake(world, id, entity, wake);
    StepRun::Travelling {
        leg_arrival,
        arrival,
    }
}

/// Nächster Prüftick eines `Wait`-Schritts nach `now`.
fn next_poll(now: SimTime) -> SimTime {
    SimTime((now.ticks() / WAIT_POLL_TICKS + 1) * WAIT_POLL_TICKS)
}

/// Der aktuelle Schritt ohne Seiteneffekte (für den Abschluss).
pub(crate) fn current_step(world: &World, task: &CurrentTask) -> Option<StepDef> {
    let frame = task.frames.last()?;
    let spec = task_spec(world, &frame.task_id)?;
    let mut step = spec.def.steps.get(usize::from(frame.index))?;
    for &alt in &frame.alternatives {
        step = step.alternatives()?.get(usize::from(alt))?;
    }
    Some(step.clone())
}

/// Was der Abschluss einer Interaktion dem Task-Schritt mitgibt (Issue #49,
/// Entwurf 4.1). Kein Zustand: nur der Rückgabeweg vom Abschluss
/// (`objects::advance_interactions`) zum Schritt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StepOutcome {
    /// `TakeGoods`: der neue Posten in der Tasche (Ziel von `bind`). Bei
    /// einem Gegenstand, was danach von ihm da ist (Issue #79).
    pub taken: Option<ItemId>,
    /// Der Gegenstand hat beim Bewegen seine ID gewechselt: alt, neu. Beim
    /// Zusammenfassen gibt es die alte nicht mehr, beim Teilen behält sie der
    /// Rest.
    pub moved: Option<(ItemId, ItemId)>,
    /// `PayForGoods`: alle Posten, die dieser Abschluss bezahlt hat.
    pub paid: Vec<ItemId>,
}

/// Abschluss eines Schritts: Ereignis, Bindings, Kompensationen, weiter zum
/// nächsten Schritt im selben Rahmen.
///
/// Waren (Issue #49): `bind` eines `Interact` bindet den genommenen Posten
/// (`Binding::Item`), wenn der Abschluss einen liefert, sonst das Objekt; an
/// einem Gegenstand ohne Rest bleibt das Binding, wie es war.
/// Die Kompensation wird danach aufgelöst und zeigt so auf den Posten.
/// Neben `discharges` entlastet jeder bezahlte Posten seine `ReturnGoods`,
/// denn `PayForGoods` bezahlt alle unbezahlten Posten des Betriebs, nicht
/// nur ein genanntes Binding.
fn complete_step(
    world: &mut World,
    id: AgentId,
    task: &mut CurrentTask,
    step: &StepDef,
    outcome: StepOutcome,
) {
    emit(world, id, task, TaskEventKind::StepFinished);
    note_empties_fate(world, task);
    // `Queue` bindet das bediente Objekt (Ziel beim Verlassen der Schlange).
    if let StepDef::Queue {
        bind: Some(name), ..
    } = step
        && let Some(object) = task.object_id()
    {
        let frame = task.frames.last_mut().expect("Rahmen vorhanden");
        frame.bindings.insert(name.clone(), Binding::Object(object));
    }
    if let StepDef::Interact {
        bind,
        compensate,
        discharges,
        ..
    } = step
        && let Some(target) = &task.target
    {
        let object = target.object().filter(|_| target.item.is_none());
        let value = outcome
            .taken
            .map(Binding::Item)
            .or(object.map(Binding::Object));
        if let Some((from, to)) = outcome.moved {
            follow_item(world, task, from, to);
        }
        let frame = task.frames.last_mut().expect("Rahmen vorhanden");
        if let (Some(name), Some(value)) = (bind, value) {
            frame.bindings.insert(name.clone(), value);
        }
        let frame = task.frames.last().expect("Rahmen vorhanden");
        let registered = compensate.as_ref().and_then(|c| {
            frame
                .resolve(c.target())
                .map(|target| RegisteredCompensation {
                    kind: CompensationKind::of(c),
                    target,
                    step: task.step,
                    discharged: false,
                })
        });
        let done: Vec<Binding> = discharges.iter().filter_map(|d| frame.resolve(d)).collect();
        for c in &mut task.compensations {
            let paid = c.kind == CompensationKind::ReturnGoods
                && matches!(c.target, Binding::Item(item) if outcome.paid.contains(&item));
            if done.contains(&c.target) || paid {
                c.discharged = true;
            }
        }
        task.compensations.extend(registered);
    }
    let frame = task.frames.last_mut().expect("Rahmen vorhanden");
    frame.index += 1;
    frame.alternatives.clear();
}

/// Meldet dem Report, wo neues Leergut blieb, wenn der Schritt eine Alternative
/// der Regel [`EMPTIES_CHOICE`] war.
fn note_empties_fate(world: &mut World, task: &CurrentTask) {
    let Some(frame) = task.frames.last() else {
        return;
    };
    // Die Regel steht nur direkt im Task, ihre Wahl also an erster Stelle.
    let Some(&index) = frame.alternatives.first() else {
        return;
    };
    let chose = task_spec(world, &frame.task_id).is_some_and(|spec| {
        let step = spec.def.steps.get(usize::from(frame.index));
        matches!(step, Some(StepDef::WeightedOf { rule, .. }) if rule == EMPTIES_CHOICE)
    });
    if let Some(fate) = EmptiesFate::of_choice(index).filter(|_| chose) {
        let now = world.resource::<Clock>().now;
        let mut events = world.resource_mut::<EmptiesEvents>();
        events.push(now, EmptiesEventKind::Fate(fate));
    }
}

/// Ein Stück von `from` liegt jetzt bei `to`. Gibt es `from` nicht mehr,
/// zeigen Bindings und Kompensationen auf `to`. Sonst wurde geteilt: `from`
/// bleibt gebunden, und eine offene Rückgabe gilt für beide Teile.
fn follow_item(world: &World, task: &mut CurrentTask, from: ItemId, to: ItemId) {
    let (old, new) = (Binding::Item(from), Binding::Item(to));
    if world.resource::<Items>().get(from).is_some() {
        let split: Vec<RegisteredCompensation> = task
            .compensations
            .iter()
            .filter(|c| c.target == old && !c.discharged)
            .map(|c| RegisteredCompensation {
                target: new,
                ..c.clone()
            })
            .collect();
        task.compensations.extend(split);
        return;
    }
    let bindings = task.frames.iter_mut().flat_map(|f| f.bindings.values_mut());
    let targets = task.compensations.iter_mut().map(|c| &mut c.target);
    for value in bindings.chain(targets).filter(|b| **b == old) {
        *value = new;
    }
}

/// Erste Kante einer Route `[here, a, b, …, ziel]`: `(a, kosten, [b, …, ziel])`.
fn first_leg(
    places: &PlaceIndex,
    route: &[PlaceId],
    access: &AccessContext,
) -> Option<(PlaceId, u64, Vec<PlaceId>)> {
    let (&from, rest) = route.split_first()?;
    let (&next, remaining) = rest.split_first()?;
    let cost = places.leg_ticks(from, next, access)?;
    Some((next, cost, remaining.to_vec()))
}

/// Entfernt den Task und gibt alles frei, was an ihm hängt: Reservierung,
/// Platz in einer Warteschlange (mit `QueueLeft`, nicht bedient), einen
/// angenommenen Ruf (`events::release_call`) und Joint einer
/// Mehrpersonen-Interaktion (einziger Weg, auf dem ein Task endet, damit
/// nichts zurückbleibt). Bricht der Agent einen laufenden Joint ab, brechen
/// die Partner mit „Mitakteur fehlt“ ab ([`leave_joint`]).
///
/// **Sicherheitsnetz (Issue #49, Entwurf 4.3):** Unbezahlte Ware bei einem
/// Agenten, dessen Task endet, geht zurück (`ReturnCause::TaskEnded`). Das
/// Netz liest [`crate::goods::Items`], nicht die Kompensationen: Der Task
/// in der Welt kann veraltet sein (der Abschluss arbeitet auf einer Kopie,
/// die eine im selben Tick registrierte `ReturnGoods` trägt). Nach
/// [`abort_task`] findet es nichts mehr; eine echte Rückgabe hier ist ein
/// Content-Fehler und zählt in `returned[(_, TaskEnded)]`.
///
/// War der Task eine Haushaltsaufgabe in Arbeit (Issue #52), gibt
/// `household::on_task_dropped` sie frei.
///
/// Der Körper in LOD 0 (Issue #119) bleibt auf einer Kante stehen; was er
/// sonst tut, regelt `nav::halt`.
pub(crate) fn drop_task(world: &mut World, id: AgentId, entity: Entity) {
    crate::nav::halt(world, entity);
    let task = world.entity_mut(entity).take::<CurrentTask>();
    // Haushaltsaufgabe in Arbeit ohne Buchung: freigeben (Issue #52).
    crate::household::on_task_dropped(world, id, entity, task.as_ref());
    // Handwerker-Task vor der Reparatur beendet: Auftrag zurück in die
    // Schlange (Issue #54, Entwurf 7.3).
    crate::craft::on_task_dropped(world, id, task.as_ref());
    // Der Spieler behält seine Ware bis zur nächsten Wahl; wann sie zurückgeht,
    // regelt `player::shop`.
    if !crate::player::by_hand(world, entity) {
        for r in crate::goods::return_all_unpaid(world, id, ReturnCause::TaskEnded) {
            if let Some(task) = task.as_ref() {
                emit(world, id, task, returned_event(r));
            }
        }
    }
    let released = world.resource_mut::<Reservations>().release(id);
    if let Some(object) = released.and_then(|r| r.key.object()) {
        touch_object(world, object);
    }
    let left = world.resource_mut::<Queues>().leave(id);
    if let Some(left) = left {
        if let Some(task) = task.as_ref()
            && left.committed
        {
            let kind = TaskEventKind::QueueLeft {
                queue: left.queue,
                served: false,
            };
            emit(world, id, task, kind);
        }
        events::sources_changed(world, Some(left.queue), None);
    }
    // Vor dem Joint: Steht er im Joint am gerufenen Slot, ist der Dienst da.
    events::release_call(world, id, entity);
    leave_joint(world, id);
}

/// Merkt sich den Ort der eben begonnenen Interaktion von `task` in
/// [`KnownPlaces`], bei einer Runde auch als Besuch ([`VisitedPlaces`]).
fn remember_place(world: &mut World, entity: Entity, task: &CurrentTask) {
    let place = task.place;
    if let Some(mut known) = world.get_mut::<KnownPlaces>(entity) {
        known.remember(place);
    }
    if on_round(world, task) {
        let now = world.resource::<Clock>().now;
        let mut entity = world.entity_mut(entity);
        let mut visited = entity.entry::<VisitedPlaces>().or_default();
        visited.get_mut().0.insert(place, now);
    }
}

/// Ist der Ort des laufenden Schritts als `LeastRecentlyVisitedPlace` gebunden?
fn on_round(world: &World, task: &CurrentTask) -> bool {
    let Some(frame) = task.frames.last() else {
        return false;
    };
    // Einzelne Interaktionen stehen nicht im Katalog und binden nur ihr Objekt.
    let Some(spec) = world
        .resource::<crate::tasks::TaskCatalog>()
        .tasks
        .get(&frame.task_id)
    else {
        return false;
    };
    spec.def.bind_at_start.iter().any(|(name, source)| {
        matches!(
            source,
            BindingSource::LeastRecentlyVisitedPlace(_) | BindingSource::DrinkingSpot(_)
        ) && frame.bindings.get(name) == Some(&Binding::Place(task.place))
    })
}

/// Startet die Interaktion des laufenden Schritts am Ziel über den Vertrag
/// oder tritt einer Mehrpersonen-Interaktion bei (auf dem Slot des Ziels).
/// `from_queue`: Durchgangsrecht nach einer Warteschlange (Issue #48). An
/// einem Gegenstand startet `item_actions::start` (Issue #79).
fn start_at_target(
    world: &mut World,
    entity: Entity,
    task: &CurrentTask,
    from_queue: bool,
) -> Result<JoinOutcome, InteractionError> {
    let target = task.target.as_ref().expect("Interact hat ein Ziel");
    if let Some(item) = target.item {
        let mode = crate::player::auto_mode(world, entity);
        return item_actions::start(world, entity, target, item, mode).map(JoinOutcome::Started);
    }
    // Beim Spieler kann die Schicht unterwegs geendet haben (Notiz 0063).
    let is_staff = task.is_staff && agent_is_staff_at(world, entity, task.place);
    // Prüft auch die Reservierung; die eigene geht dabei in die Belegung über.
    start_or_join(
        world,
        entity,
        target.object_entity,
        &target.interaction_id,
        Some(&target.slot),
        InteractionContext {
            from_queue,
            mode: crate::player::auto_mode(world, entity),
            ..InteractionContext::npc(true, is_staff)
        },
    )
}

/// Löst der `Interact`-Schritt (`id`/`tag`, `at`) auf das Ziel `target`
/// auf? Gleiche Interaktion und gleiches Objekt: als Objekt-Binding oder als
/// Ort, in dessen Einheit es steht (Durchgangsrecht, Issue #48).
fn admits(
    world: &World,
    frame: &TaskFrame,
    id: &Option<String>,
    tag: &Option<String>,
    at: &str,
    target: &StepTarget,
) -> bool {
    let Some(matcher) = InteractionMatch::of(id, tag) else {
        return false;
    };
    let interaction_matches = world
        .resource::<crate::objects::ObjectCatalog>()
        .interactions
        .get(&target.interaction_id)
        .is_some_and(|i| matcher.matches(i));
    interaction_matches
        && match frame.resolve(at) {
            Some(Binding::Object(object)) => object == target.object_id,
            Some(Binding::Place(place)) => binding_place(world, Binding::Object(target.object_id))
                .is_some_and(|p| {
                    world
                        .resource::<PlaceIndex>()
                        .places_in_unit(place)
                        .contains(&p)
                }),
            Some(Binding::Item(_)) | None => false,
        }
}

/// Reiht den Agenten an der Schlange `queue` (Ort `place`) ein: Ankunft in
/// der Sammelstelle (`settle_queues` schreibt sie am Tickende fest), Phase
/// [`TaskPhase::Queued`] bis zur Ungeduldsgrenze, die auch `expected_end`
/// ist (`expected_end` als Wartezeit würde eine Kundin ohne Personal im
/// Report als steckend zählen). Geweckt wird zur Grenze, gedeckelt auf die
/// Höchstdauer.
fn enqueue(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    mut task: CurrentTask,
    queue: ObjectId,
    place: PlaceId,
    serves: &str,
) -> StepRun {
    let now = world.resource::<Clock>().now;
    let until = patience_end(world, entity, &task);
    world.resource_mut::<Queues>().arrive(Arrival {
        at: now,
        agent: id,
        queue,
        place,
        serves: serves.to_owned(),
        patience_until: until,
    });
    task.phase = TaskPhase::Queued { queue, until };
    task.expected_end = until;
    world.entity_mut(entity).insert(task);
    schedule_wake(world, id, entity, until);
    StepRun::Queued { until }
}

/// Ungeduldsgrenze, wenn das Warten jetzt beginnt. Von Hand gesteuert wird der
/// Spieler nicht ungeduldig, er geht selbst oder wird untätig (`player::act`). Für ihn
/// gilt nur die Höchstdauer.
fn patience_end(world: &World, entity: Entity, task: &CurrentTask) -> SimTime {
    match task.deadline {
        Some(deadline) if crate::player::by_hand(world, entity) => deadline,
        _ => {
            let now = world.resource::<Clock>().now;
            capped(task, now + patience_in_world(world, entity, task))
        }
    }
}

/// Gibt dem Agenten `ticks` mehr Zeit: Höchstdauer seines Tasks und, in einer Schlange, seine
/// Geduld. So kostet es niemanden etwas, auf den Spieler an der Kasse zu warten (Notiz 0066).
/// Die alte Weckung kommt dann zu früh, und die Schlange weckt ihn neu ([`advance_queued`]).
pub(crate) fn grant_time(world: &mut World, id: AgentId, ticks: u64) {
    let Some(&entity) = world.resource::<AgentIndex>().0.get(&id) else {
        return;
    };
    let Some(mut task) = world.get_mut::<CurrentTask>(entity) else {
        return;
    };
    task.deadline = task.deadline.map(|d| d + ticks);
    if let TaskPhase::Queued { until, .. } = &mut task.phase {
        *until = *until + ticks;
        let until = *until;
        task.expected_end = until;
        world.resource_mut::<Queues>().set_patience(id, until);
    }
}

/// Wer in einer Schlange steht, wartet ab jetzt neu: Der Autopilot hat ein- oder
/// ausgeschaltet, damit gilt die andere Regel aus [`patience_end`]. Phase, erwartetes
/// Ende, Eintrag in der Schlange und Weckung bleiben gleich.
///
/// Geweckt wird für jetzt, vor `advance_tasks`; [`advance_queued`] plant danach die
/// Weckung zur Grenze. Eine Weckung erst zur Grenze löschte die schon geplante, mit der
/// der Vorderste bedient wird.
pub(crate) fn renew_patience(world: &mut World, id: AgentId, entity: Entity) {
    let Some(task) = world.get::<CurrentTask>(entity) else {
        return;
    };
    let TaskPhase::Queued { queue, .. } = task.phase else {
        return;
    };
    let until = patience_end(world, entity, task);
    if let Some(mut task) = world.get_mut::<CurrentTask>(entity) {
        task.phase = TaskPhase::Queued { queue, until };
        task.expected_end = until;
    }
    let mut queues = world.resource_mut::<Queues>();
    queues.set_patience(id, until);
    let now = world.resource::<Clock>().now;
    schedule_wake(world, id, entity, now);
}

/// Vorderster einer Schlange mit bereitem Dienst (`queues::service_ready`):
/// Schlange verlassen (`QueueLeft`, bedient), `bind` auf das bediente
/// Objekt, im selben Tick weiter mit dem Durchgangsrecht für dieses Ziel.
fn leave_queue_served(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    mut task: CurrentTask,
    queue: ObjectId,
    target: StepTarget,
) {
    world.resource_mut::<Queues>().leave(id);
    events::sources_changed(world, Some(queue), None);
    let kind = TaskEventKind::QueueLeft {
        queue,
        served: true,
    };
    emit(world, id, &task, kind);
    let Some(step) = current_step(world, &task) else {
        abort_task(world, id, entity, &task, AbortReason::ContractFailed);
        return;
    };
    task.target = Some(target.clone());
    complete_step(world, id, &mut task, &step, StepOutcome::default());
    let access = agent_access(world, entity);
    run_steps(world, id, entity, task, None, true, &access, Some(target));
}

/// Am Slot einer Mehrpersonen-Interaktion, deren übrige Akteure fehlen:
/// Phase [`TaskPhase::AwaitingPartners`] bis `jetzt + partner_wait`, Ereignis
/// `AwaitingPartners` (kein `Arrived`, das folgt beim Start), Weckung zur
/// Frist. Liefert die Frist.
fn await_partners(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    mut task: CurrentTask,
) -> SimTime {
    let now = world.resource::<Clock>().now;
    let until = now + world.resource::<QueueRules>().partner_wait_ticks();
    task.phase = TaskPhase::AwaitingPartners { until };
    task.expected_end = until;
    emit(world, id, &task, TaskEventKind::AwaitingPartners { until });
    let wake = capped(&task, until);
    world.entity_mut(entity).insert(task);
    schedule_wake(world, id, entity, wake);
    until
}

/// Eine Mehrpersonen-Interaktion hat begonnen (`objects::start_or_join`):
/// Die wartenden Mitglieder `partners` wechseln in die Interaktion bis
/// `ends_at`, jedes mit genau einem `Arrived`, und werden zu ihrem Ende
/// geweckt. Mitglieder ohne Task (nur in Tests) haben nur ihre
/// `ActiveInteraction`.
pub(crate) fn joint_started(world: &mut World, partners: &[(AgentId, Entity)], ends_at: SimTime) {
    let now = world.resource::<Clock>().now;
    for &(id, entity) in partners {
        let Some(mut task) = world.get::<CurrentTask>(entity).cloned() else {
            continue;
        };
        remember_place(world, entity, &task);
        task.phase = TaskPhase::Interacting { ends_at };
        task.expected_end = ends_at;
        emit(world, id, &task, TaskEventKind::Arrived { ends_at });
        let wake = interaction_wake(Some(&task), ends_at, now);
        world.entity_mut(entity).insert(task);
        schedule_wake(world, id, entity, wake);
    }
}

/// Bricht den Task ab: Ereignis, offene Kompensationen genau einmal in
/// umgekehrter Reihenfolge ihrer Registrierung, Malus (sofern
/// [`AbortReason::penalizes`]), Reservierung frei. Eine
/// laufende Interaktion endet ohne Abschlusseffekte. Der Agent wählt im
/// Folgetick neu.
pub(crate) fn abort_task(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    task: &CurrentTask,
    reason: AbortReason,
) {
    let now = world.resource::<Clock>().now;
    emit(world, id, task, TaskEventKind::Aborted(reason));
    // Grund für die Zähler des Auftrags, vor `drop_task` (Issue #54).
    crate::craft::note_abort(world, id, task, reason);
    let ended = world.get::<crate::ActiveInteraction>(entity).cloned();
    cancel_interaction(world, id, entity);
    for c in task.compensations.iter().rev().filter(|c| !c.discharged) {
        // `ReturnGoods` (Issue #49): unbezahlte Ware zurück in die Auslage,
        // genau einmal (`return_goods` prüft selbst). `CancelOrder` (Issue
        // #54, Entwurf 7.2) storniert den eigenen Auftrag am Objekt; ist er
        // schon erledigt oder aufgegeben, findet es nichts. Die
        // Test-Kompensation wirkt nicht auf die Welt.
        if c.kind == CompensationKind::ReturnGoods
            && let Binding::Item(item) = c.target
            && let Some(r) =
                crate::goods::return_goods(world, id, item, ReturnCause::Aborted(reason))
        {
            emit(world, id, task, returned_event(r));
        }
        if c.kind == CompensationKind::CancelOrder
            && let Binding::Object(object) = c.target
        {
            crate::craft::cancel_order(world, id, object, now);
        }
        let kind = TaskEventKind::CompensationRan {
            kind: c.kind,
            target: c.target,
            registered_at: c.step,
        };
        emit(world, id, task, kind);
    }
    // Der Spieler trägt Ware auch ohne `ReturnGoods` (Notiz 0050).
    if crate::player::is_player(world, entity) {
        for r in crate::goods::return_all_unpaid(world, id, ReturnCause::Aborted(reason)) {
            emit(world, id, task, returned_event(r));
        }
        // Der Autopilot fängt eine Kiste immer an der Palette an. Von Hand behält er sie.
        if !crate::player::by_hand(world, entity) {
            crate::player::gig::put_back(world, id);
        }
    }
    if reason.penalizes(&task.phase) {
        let cooldown = world.resource::<DecisionRules>().abort_cooldown_ticks();
        match world.get_mut::<TaskPenalties>(entity) {
            Some(mut penalties) => penalties.penalize(&task.task_id, now, cooldown),
            None => {
                let mut penalties = TaskPenalties::default();
                penalties.penalize(&task.task_id, now, cooldown);
                world.entity_mut(entity).insert(penalties);
            }
        }
    }
    drop_task(world, id, entity);
    if let Some(mut log) = world.get_mut::<DecisionLog>(entity) {
        log.next_trigger = DecisionTrigger::TaskAborted;
    }
    // Beim Auszug kommen Kaution und „Wegzug“ noch, erst danach schließt der Rückblick.
    if let Some(active) = ended.filter(|_| reason != AbortReason::MovedOut) {
        crate::player::recap::interaction_ended(world, entity, &active, now);
    }
    schedule_wake(world, id, entity, now + 1);
}

/// `GoodsReturned` zu einer Rückgabe.
fn returned_event(r: crate::goods::Returned) -> TaskEventKind {
    TaskEventKind::GoodsReturned {
        item: r.item,
        good: r.good,
        qty: r.qty,
        cause: r.cause,
    }
}

/// Bricht den Task des Agenten mit `reason` ab, wie es ein Ereignis täte
/// (Testhilfe; `ShopClosing` löst erst #51 in der Sim aus). Ohne Task
/// passiert nichts.
#[cfg(any(test, feature = "test-hooks"))]
pub(crate) fn abort_for_test(world: &mut World, entity: Entity, reason: AbortReason) {
    let Some(task) = world.get::<CurrentTask>(entity).cloned() else {
        return;
    };
    let id = world
        .get::<crate::components::Agent>(entity)
        .expect("Agent")
        .id;
    abort_task(world, id, entity, &task, reason);
}

/// Verfall von Reservierungen (zu Beginn von [`advance_tasks`]), nach
/// `AgentId`. Ein noch reisender Inhaber bricht mit „Reservierung verfallen“ ab
/// und wählt im Folgetick neu. Der Verfallszeitpunkt ist ein Ereignis für den
/// Ereignissprung (`Reservations::next_expiry`).
fn expire_reservations(world: &mut World, now: SimTime) {
    if world
        .resource::<Reservations>()
        .next_expiry()
        .is_none_or(|t| t > now)
    {
        return;
    }
    let expired = world.resource::<Reservations>().expired(now);
    for id in expired {
        let entity = world.resource::<AgentIndex>().0.get(&id).copied();
        let task = entity.and_then(|e| world.get::<CurrentTask>(e).cloned());
        match (entity, task) {
            (Some(entity), Some(task)) if task.is_travelling() => {
                abort_task(world, id, entity, &task, AbortReason::ReservationExpired);
            }
            _ => {
                let released = world.resource_mut::<Reservations>().release(id);
                if let Some(object) = released.and_then(|r| r.key.object()) {
                    touch_object(world, object);
                }
            }
        }
    }
}

/// Ausführung in `SimSet::Execute`: zuerst verfallene Reservierungen, dann für
/// alle in diesem Tick geweckten Agenten mit laufendem Task, sequentiell nach
/// `AgentId`: Höchstdauer, Ankünfte, Prüfung wartender Schritte.
pub fn advance_tasks(world: &mut World) {
    let now = world.resource::<Clock>().now;
    {
        crate::trace_span!("travel_expire_reservations");
        expire_reservations(world, now);
    }
    crate::trace_span!("travel_arrivals");
    let due: Vec<(AgentId, Entity)> = {
        let index = &world.resource::<AgentIndex>().0;
        world
            .resource::<DueAgents>()
            .0
            .iter()
            .filter_map(|id| index.get(id).map(|&e| (*id, e)))
            .collect()
    };
    for (id, entity) in due {
        let Some(task) = world.get::<CurrentTask>(entity).cloned() else {
            continue;
        };
        // Höchstdauer: eine Interaktion, die genau jetzt endet, darf fertig
        // werden (`advance_interactions` prüft danach den nächsten Schritt).
        let finishing = matches!(task.phase, TaskPhase::Interacting { ends_at } if ends_at <= now);
        if task.deadline.is_some_and(|d| now >= d) && !finishing {
            abort_task(world, id, entity, &task, AbortReason::TimeLimit);
            continue;
        }
        match task.phase.clone() {
            TaskPhase::Travelling {
                next,
                leg_arrival,
                remaining,
            } => {
                if now < leg_arrival {
                    // Zu früh geweckt: Ankunft bleibt das nächste Ereignis.
                    let wake = capped(&task, leg_arrival);
                    schedule_wake(world, id, entity, wake);
                    continue;
                }
                let mut access = agent_access(world, entity);
                access.locked_places.extend(task.avoided.iter().copied());
                arrive_at(world, id, entity, task, next, remaining, &access);
            }
            TaskPhase::Waiting { until } => {
                let frame = task.frames.last().expect("Rahmen vorhanden").clone();
                let Some(step) = current_step(world, &task) else {
                    abort_task(world, id, entity, &task, AbortReason::ContractFailed);
                    continue;
                };
                let StepDef::Wait { until: cond, .. } = &step else {
                    abort_task(world, id, entity, &task, AbortReason::ContractFailed);
                    continue;
                };
                if wait_condition_holds(world, &frame.bindings, cond) {
                    let mut task = task;
                    complete_step(world, id, &mut task, &step, StepOutcome::default());
                    let access = agent_access(world, entity);
                    run_steps(world, id, entity, task, None, true, &access, None);
                } else if now >= until {
                    abort_task(world, id, entity, &task, AbortReason::TimeLimit);
                } else {
                    let wake = capped(&task, next_poll(now).min(until));
                    schedule_wake(world, id, entity, wake);
                }
            }
            TaskPhase::AwaitingPartners { until } => {
                // Wartefrist auf die übrigen Akteure abgelaufen (Malus, siehe
                // `AbortReason::penalizes`); sonst bleibt die Frist das
                // nächste Ereignis.
                if now >= until && crate::player::till::on_duty(world, entity) {
                    // Der Spieler an der Kasse wartet, solange er im Dienst ist.
                    let until = now + world.resource::<QueueRules>().partner_wait_ticks();
                    let mut task = task;
                    task.phase = TaskPhase::AwaitingPartners { until };
                    task.expected_end = until;
                    world.entity_mut(entity).insert(task);
                    schedule_wake(world, id, entity, until);
                } else if now >= until {
                    abort_task(world, id, entity, &task, AbortReason::PartnerMissing);
                } else {
                    let wake = capped(&task, until);
                    schedule_wake(world, id, entity, wake);
                }
            }
            TaskPhase::Queued { queue, until } => {
                advance_queued(world, id, entity, task, queue, until);
            }
            TaskPhase::Interacting { .. } => {}
        }
    }
}

/// Zweig [`TaskPhase::Queued`] von [`advance_tasks`] (Entwurf #48,
/// Abschnitt 2.2). Die Höchstdauer ist schon geprüft; weil die
/// Ungeduldsgrenze auf sie gedeckelt ist, gewinnt bei Gleichstand das
/// Zeitlimit.
///
/// - Noch nicht festgeschrieben (Ankunft dieses Ticks): nichts tun.
/// - Vorne ohne zulässiges Objekt (geschlossen, defekt, zu wenig Geld):
///   Abbruch „Bedingung nicht erfüllt“, bei fehlender Deckung „Geld reicht
///   nicht“ (Issue #49); er blockiert die Schlange nicht.
/// - Vorne mit bereitem Dienst: bedient, weiter im selben Tick.
/// - Sonst bei der Ungeduldsgrenze Abbruch „Ungeduld“, davor neu wecken zur
///   Grenze (`settle_queues` hat die Weckung womöglich vorgezogen).
fn advance_queued(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    task: CurrentTask,
    queue: ObjectId,
    until: SimTime,
) {
    let now = world.resource::<Clock>().now;
    let (in_queue, committed, front) = {
        let queues = world.resource::<Queues>();
        (
            queues.queue_of(id) == Some(queue),
            queues.position(id).is_some(),
            queues.front(queue) == Some(id),
        )
    };
    if !in_queue {
        abort_task(world, id, entity, &task, AbortReason::ContractFailed);
        return;
    }
    if !committed {
        return;
    }
    if front {
        if admissible_objects(world, queue, id).is_empty() {
            // „Geld reicht nicht“ nur, wenn genau das am bedienten Objekt
            // scheitert (Issue #49); sonst wie bisher.
            let reason = match admission_failure(world, queue, id) {
                Some(InteractionError::ConditionFailed(
                    Condition::MoneyCoversGoods | Condition::MoneyAtLeast(_),
                )) => AbortReason::InsufficientFunds,
                _ => AbortReason::ContractFailed,
            };
            abort_task(world, id, entity, &task, reason);
            return;
        }
        if let Some(target) = service_ready(world, queue, id) {
            leave_queue_served(world, id, entity, task, queue, target);
            return;
        }
    }
    if now >= until {
        abort_task(world, id, entity, &task, AbortReason::Impatience);
    } else {
        let wake = capped(&task, until);
        schedule_wake(world, id, entity, wake);
    }
}

/// Der Agent erreicht `next` (oder steht vor der Tür, wenn er nicht hinein darf).
fn arrive_at(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    mut task: CurrentTask,
    next: PlaceId,
    remaining: Vec<PlaceId>,
    access: &AccessContext,
) {
    let now = world.resource::<Clock>().now;
    let at_now = AccessContext {
        time: Some(now),
        ..access.clone()
    };
    let places = world.resource::<PlaceIndex>();
    if places.can_enter(next, &at_now) {
        let from = world.get::<Location>(entity).map(|l| l.place);
        crate::nav::enter_after_all(world, id, entity);
        world.entity_mut(entity).insert(Location { place: next });
        crate::nav::arrive_without_path(world, id, entity, from, next);
        crate::player::door::close_behind(world, from, next);
        // Raumklima (Notiz 0023): Die Abbauraten des neuen Raums gelten ab
        // diesem Tick.
        crate::climate::refresh_agent(world, entity);
        // Personal betritt den Laden: Wartende dort werden neu geprüft.
        if current_role(world, entity).is_some() {
            touch_unit(world, next);
        }
        if remaining.is_empty() {
            if task.target.is_none() {
                let Some(step) = current_step(world, &task) else {
                    abort_task(world, id, entity, &task, AbortReason::ContractFailed);
                    return;
                };
                // `Queue` am Ort der Schlange: einreihen (dieselbe Wahl wie
                // bei der Abfahrt, Weg 0).
                if let StepDef::Queue { at, serves, .. } = &step {
                    let frame = task.frames.last().expect("Rahmen vorhanden");
                    let selected = frame
                        .resolve(at)
                        .and_then(|b| {
                            select_queue(
                                world,
                                next,
                                now,
                                b,
                                serves,
                                &Routes::direct(world.resource::<PlaceIndex>(), access),
                            )
                        })
                        .filter(|(q, ..)| !is_full(world, *q));
                    match selected {
                        Some((queue, place, _)) => {
                            task.place = place;
                            enqueue(world, id, entity, task, queue, place, serves);
                        }
                        None => abort_task(world, id, entity, &task, AbortReason::ContractFailed),
                    }
                    return;
                }
                // `GoTo` am Ziel: nächster Schritt im selben Tick.
                complete_step(world, id, &mut task, &step, StepOutcome::default());
                let access = agent_access(world, entity);
                run_steps(world, id, entity, task, None, true, &access, None);
                return;
            }
            // Am Ziel: Interaktion über den Vertrag starten.
            match start_at_target(world, entity, &task, false) {
                Ok(JoinOutcome::Waiting) => {
                    await_partners(world, id, entity, task);
                }
                Ok(JoinOutcome::Started(ends_at)) => {
                    remember_place(world, entity, &task);
                    task.phase = TaskPhase::Interacting { ends_at };
                    task.expected_end = ends_at;
                    emit(world, id, &task, TaskEventKind::Arrived { ends_at });
                    let wake = interaction_wake(Some(&task), ends_at, now);
                    world.entity_mut(entity).insert(task);
                    schedule_wake(world, id, entity, wake);
                }
                Err(err) => {
                    let reason = start_failure(&err);
                    abort_task(world, id, entity, &task, reason);
                }
            }
            return;
        }
        let mut route = vec![next];
        route.extend(remaining);
        continue_or_reroute(world, id, entity, task, &route, access);
        return;
    }
    // Nicht hineingekommen: vom aktuellen Ort aus Umweg ohne `next`.
    reroute(world, id, entity, task, next, access);
}

/// Sucht vom aktuellen Ort einen Weg zum Ziel, der `avoid` und alle zuvor auf
/// dieser Reise blockierten Orte meidet, und setzt die Reise fort; ohne Weg
/// bricht der Task mit „Ziel unerreichbar“ ab. Weil jeder blockierte Ort nur
/// einmal verworfen wird, endet jede Reise nach endlich vielen Umwegen.
/// Erwartetes Ende und geplante Wegzeit folgen dem neuen Weg.
fn reroute(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    mut task: CurrentTask,
    avoid: PlaceId,
    access: &AccessContext,
) {
    let now = world.resource::<Clock>().now;
    let here = world.get::<Location>(entity).map(|l| l.place);
    task.avoided.insert(avoid);
    let mut avoiding = access.clone();
    avoiding.locked_places.extend(task.avoided.iter().copied());
    let route = here.and_then(|h| {
        world
            .resource::<PlaceIndex>()
            .route(h, task.place, &avoiding)
    });
    match route {
        Some(route) if route.places.len() > 1 => {
            // Abfahrt dieses Schritts: Ankunft minus geplante Wegzeit (bleibt
            // über Umwege gleich, bei Ein-Schritt-Tasks der Task-Beginn).
            let departed =
                SimTime::from_ticks(task.expected_end.ticks() - task.planned_route_ticks);
            task.expected_end = now + route.cost_ticks;
            task.planned_route_ticks = (now - departed) + route.cost_ticks;
            world
                .resource_mut::<Reservations>()
                .renew(id, task.expected_end);
            if !continue_from(world, id, entity, task.clone(), &route.places, &avoiding) {
                abort_task(world, id, entity, &task, AbortReason::Unreachable);
            }
        }
        _ => abort_task(world, id, entity, &task, AbortReason::Unreachable),
    }
}

/// Setzt die Reise ab `route[0]` (aktueller Ort) mit der nächsten Kante fort.
/// Ist die nächste Kante gesperrt, wird einmal ein Umweg gesucht.
fn continue_or_reroute(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    task: CurrentTask,
    route: &[PlaceId],
    access: &AccessContext,
) {
    if !continue_from(world, id, entity, task.clone(), route, access) {
        match route.get(1) {
            Some(&blocked) => reroute(world, id, entity, task, blocked, access),
            None => abort_task(world, id, entity, &task, AbortReason::Unreachable),
        }
    }
}

/// Plant die nächste Kante ab `route[0]`; `false`, wenn sie nicht begehbar ist.
fn continue_from(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    mut task: CurrentTask,
    route: &[PlaceId],
    access: &AccessContext,
) -> bool {
    let now = world.resource::<Clock>().now;
    let leg = first_leg(world.resource::<PlaceIndex>(), route, access);
    let Some((next, leg_ticks, remaining)) = leg else {
        return false;
    };
    let leg_arrival = now + leg_ticks.max(1);
    task.phase = TaskPhase::Travelling {
        next,
        leg_arrival,
        remaining,
    };
    let wake = capped(&task, leg_arrival);
    world.entity_mut(entity).insert(task);
    crate::nav::start_edge(world, id, entity, route[0]);
    schedule_wake(world, id, entity, wake);
    true
}

/// Abschluss einer Interaktion (aus `advance_interactions`): Schritt beenden
/// und im selben Tick den nächsten beginnen; nach dem letzten Schritt endet
/// der Task. Ohne Task (nur in Tests) nur Neuwahl im Folgetick.
///
/// Steuert sich der Spieler selbst, endet der Task hier: Was der Autopilot begonnen hat
/// oder er selbst, geht nach diesem Schritt nicht von allein weiter (Notiz 0058).
/// Unbezahlte Ware bleibt dann in seiner Hand (`player::shop`).
///
/// `outcome` trägt genommene und bezahlte Posten zum Schritt (Issue #49);
/// alle Aufrufer außer dem Abschluss mit Waren übergeben den Standardwert.
pub(crate) fn finish_interaction(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    now: SimTime,
    outcome: StepOutcome,
) {
    let Some(mut task) = world.get::<CurrentTask>(entity).cloned() else {
        drop_task(world, id, entity);
        if let Some(mut log) = world.get_mut::<DecisionLog>(entity) {
            log.next_trigger = DecisionTrigger::TaskEnded;
        }
        schedule_wake(world, id, entity, now + 1);
        return;
    };
    let Some(step) = current_step(world, &task) else {
        finish_task(world, id, entity, &task, now);
        return;
    };
    complete_step(world, id, &mut task, &step, outcome);
    if crate::player::by_hand(world, entity) {
        finish_task(world, id, entity, &task, now);
        return;
    }
    let access = agent_access(world, entity);
    run_steps(world, id, entity, task, None, true, &access, None);
}

/// Abschluss einer Interaktion gescheitert (Issue #49, Entwurf 3.3): Der
/// Waren-Plan geht nicht mehr auf oder die Buchung wurde abgelehnt. Mit Task
/// bricht er mit `reason` ab ([`abort_task`]: Interaktion ohne
/// Abschlusseffekte beenden, offene Kompensationen, Malus, Joint verlassen).
/// Ohne Task (nur in Tests) endet nur die Interaktion, ohne Ereignis; der Agent
/// wählt im Folgetick neu.
pub(crate) fn fail_interaction(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    reason: AbortReason,
) {
    if let Some(task) = world.get::<CurrentTask>(entity).cloned() {
        abort_task(world, id, entity, &task, reason);
        return;
    }
    let now = world.resource::<Clock>().now;
    cancel_interaction(world, id, entity);
    drop_task(world, id, entity);
    if let Some(mut log) = world.get_mut::<DecisionLog>(entity) {
        log.next_trigger = DecisionTrigger::TaskAborted;
    }
    schedule_wake(world, id, entity, now + 1);
}

/// Task fertig: Ereignis, Task entfernen, im Folgetick neu wählen.
fn finish_task(world: &mut World, id: AgentId, entity: Entity, task: &CurrentTask, now: SimTime) {
    emit(world, id, task, TaskEventKind::Finished);
    drop_task(world, id, entity);
    if let Some(mut log) = world.get_mut::<DecisionLog>(entity) {
        log.next_trigger = DecisionTrigger::TaskEnded;
    }
    schedule_wake(world, id, entity, now + 1);
}

#[cfg(test)]
mod tests;
