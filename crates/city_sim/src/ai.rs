//! Aktionswahl (Utility-AI), Ebene 2 des NPC-Modells (Umsetzungsplan M1,
//! Aufgabe 1.7; Projektplan „Ebene 2: Aktionswahl“, „Erklärbarkeit“,
//! „Identität und Persönlichkeit“).
//!
//! Ein geweckter Agent (Auslöser: Start, Task beendet, Planblock wechselt,
//! Leerlauf abgelaufen) wählt seinen nächsten Task:
//!
//! Kandidaten sind Tasks (Umsetzungsplan M2, Aufgabe 2.1, Notiz 0021): jede
//! Interaktion als impliziter Ein-Schritt-Task und die zusammengesetzten Tasks
//! aus `tasks.ron`. Für Ein-Schritt-Tasks gilt:
//!
//! 1. **Sammeln**, stufenweise: Smart Objects im aktuellen Raum → im Gebäude →
//!    an bekannten Orten (Wohnung, Arbeitsplatz, zuletzt besuchte Orte; jeweils
//!    die ganze Einheit). Unbekannte Läden werden nicht gefunden.
//! 2. **Filtern**: Interaktionsvertrag (Modus, Slot-Bindung, freier Slot,
//!    Objekt-Flags wie `broken`), Erreichbarkeit über den Ortsgraph, Zugang und
//!    Öffnungszeiten **bei Ankunft**, Anlass (ein Hauptbedürfnis der
//!    Interaktion muss spürbar sein, Notiz 0017).
//! 3. **Bewerten**: `Σ w_b · s_b · u_b(Wert_b) · Δ_b − Wegkosten − Planabweichung
//!    + Vorlieben`. `w` kommt aus der Persönlichkeit, `s` aus den Status-Effekten
//!    (Faktor je Tag des Kandidaten, sonst 1; als eigener Teilscore
//!    [`CandidateScore::status_bonus`]), `u` ist die Dringlichkeitskurve, `Δ` der
//!    beworbene Gewinn (gedeckelt auf das, was bis 100 fehlt). Pflichtaufgaben
//!    der eigenen Rolle am eigenen Arbeitsplatz bewerten den Pflichtdruck
//!    (`needs::duty_urgency`).
//! 4. **Auswählen**: je Task nur die beste Instanz (gleicher Task an mehreren
//!    Objekten oder Orten zählt einmal, bei gleichem Score die kleinste
//!    `ObjectId`; Notiz 0030, Issue #65), dann gewichtete Zufallswahl unter
//!    den besten drei Kandidaten (mit positivem Score und mindestens
//!    `min_share_of_best` des besten), genau ein Wurf aus dem `AgentRng`. Bei
//!    Durst unter `critical_thirst` bleibt davon nur, was ihn löscht (Notiz 0022).
//! 5. **Protokollieren** im [`DecisionLog`]. Das Protokoll geht weder in den
//!    Zustands-Hash noch in den Speicherstand und ändert keine Entscheidung.
//!
//! Die Bewertung liest nur (Phase 1, parallelisierbar). Die Auswahl läuft
//! sequentiell in `AgentId`-Reihenfolge (Phase 2). Wollen mehrere Agenten
//! denselben Slot, gewinnt die früheste geschätzte Ankunft, bei Gleichstand die
//! kleinere `AgentId` (Phase 3, `reservations`, Entscheidungsnotiz 0009). Der
//! Start folgt wieder nach `AgentId` (Phase 4); Verlierer wählen im Folgetick
//! neu.
//!
//! Zusammengesetzte Tasks werden über ihre Schritte geschätzt (Wegsumme über
//! alle Schrittorte, erwartete Dauer, Zugang bei geschätzter Ankunft) und mit
//! derselben Formel bewertet; Werbung und Tags kommen aus dem Task-Kopf.
//! Die Dauer ist kein Score-Term: Sie begrenzt nur, was angeboten wird
//! (Höchstdauer, Aufbruch zur Schicht). Ein abgebrochener Task trägt zwei
//! Spielstunden lang den Malus [`ABORT_PENALTY`].
//!
//! Den gewählten Task führt `execution` aus: im aktuellen Raum sofort, sonst
//! nach einer Reise über den Ortsgraph (`execution::CurrentTask`). Während der
//! Reise, des Wartens und der Interaktion entscheidet der Agent nicht neu.

use crate::business::CustomerHoursView;
use crate::choice::{self, RETURN_ALL_TASK, RETURN_EMPTIES_TASK};
use crate::components::{Agent, Needs};
use crate::day_plan::{
    BlockHardness, BlockKind, DayPlans, MORNING_TAG, PlanBlock, Role, RoleCatalog, SLEEP_TAG,
};
use crate::determinism::{StateHasher, agent_rng};
use crate::economy::{
    AccountId, household_account, household_balance, household_members, interaction_price,
    money_condition_met, money_cost,
};
use crate::events::{self, CallKey, Calls, Inbox, Interrupted, SimEvent, can_take_call};
use crate::execution::{
    AbortReason, BeginOutcome, CurrentTask, PlaceLocks, TaskChoice, begin_task, drop_task,
    interaction_wake, schedule_wake,
};
use crate::goods::{
    self, ActorGoods, ActorRights, CarryCapacity, HeldGoods, ItemRules, ObjectInWorld,
    held_in_world,
};
use crate::household::{
    self as household, ChoreRules, HouseholdChores, INGREDIENT_TAG, PANTRY_TAG, pantry_need,
    pantry_stock,
};
use crate::joint::QueueRules;
use crate::needs::{
    DUTY_PRESSURE, HOUSEHOLD_PRESSURE, NeedGains, NeedRates, agent_rates, duty_urgency, needs_at,
};
use crate::objects::{
    ActiveInteraction, InteractionContext, ObjectCatalog, ObjectState, ObjectsByPlace, SmartObject,
    WAKE_BUFFER_TICKS, check_contract, need_wake_time, pays_once,
};
use crate::pastime;
use crate::player::gig;
use crate::player::job::{self, staff_role};
use crate::player::lodging;
use crate::population::HouseholdMember;
use crate::queues::{
    admissible_targets, expected_wait_ticks, is_full, patience_ticks, select_queue,
};
use crate::rent::moving_day::{HomeBy, moves_on};
use crate::rent::owes_rent;
use crate::reservations::{ReservationKey, SlotKey};
use crate::scheduler::{
    AgentIndex, AgentRng, DueAgents, IDLE_MINUTES, SimLod, WakeCounter, WakeStats, random_minutes,
};
use crate::tasks::{
    ABORT_PENALTY, ActorSide, Binding, InteractionMatch, OBJECT_BINDING, StepTarget, TaskCatalog,
    TaskPenalties, TaskSpec, actor_slot, binding_place, expected_ticks, goods_rules, select_object,
    slot_free_for, target_admissible, target_at_object, target_startable, task_spec,
    wait_condition_holds,
};
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::{
    AccessContext, AccessPurpose, BindingSource, DecisionBalance, DistrictLayout, Entry,
    ExecutionMode, Interaction, NeedDef, PlaceCategory, PlaceMeta, Registry, RoleDef,
    SHOP_LEAVE_TASK, SlotBinding, StepDef, TaskCondition, WaitCondition, binding_name,
};
use city_core::{AgentId, HouseholdId, ItemId, Money, ObjectId, PlaceId, SimTime};
use city_nav::{CostSearch, Route};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::Rng;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Bonus für Schlaf in der Schlafenszeit (harter Schlaf- oder Nachtblock),
/// auch bei voller Energie (Notiz 0014).
pub const PLAN_BONUS_BEDTIME: f32 = 20.0;
/// Notdusche in der Schlafenszeit (Issue #54, Nachtrag zu Notiz 0022): Liegt
/// die Hygiene im harten Schlaf- oder Nachtblock unter diesem Wert, entfällt
/// die Planstrafe für Kandidaten, die Hygiene bringen. `bed.sleep` weckt mit
/// `wake_below` bei derselben Schwelle; die Ladeprüfung der Tests hält beide
/// gleich, sonst legte sich der Geweckte gleich wieder hin.
pub const NIGHT_HYGIENE_FLOOR: f32 = 10.0;
/// Bedürfnis der Notdusche.
const HYGIENE_NEED: &str = "hygiene";
/// Tag für Handlungen, die man lieber im eigenen Haus erledigt ([`away_bath`]).
const OWN_BATH_TAG: &str = "own_bath";
/// Kürzeste sinnvolle Interaktion mit Wecker (Schlaf vor der Schicht, Notiz
/// 0012); bleibt bis zum Wecken weniger, gilt sie als Verstoß gegen die Schicht.
pub const MIN_ALARM_WINDOW_TICKS: u64 = 60 * SimTime::TICKS_PER_MINUTE;
/// Vorlauf vor dem Schichtbeginn zusätzlich zur Wegzeit: So früh bricht ein
/// Beschäftigter zur Pflicht auf (Notiz 0013).
pub const DUTY_LEAD_TICKS: u64 = 5 * SimTime::TICKS_PER_MINUTE;
/// Bedürfnisse, die vor der Schicht Vorrang haben können (Notiz 0053) und für
/// die sich das Warten auf ein belegtes Objekt lohnt (Notiz 0022).
/// Energie fehlt: Vor dem Aufbruch hilft gegen Müdigkeit nichts mehr.
const PRE_SHIFT_NEEDS: [&str; 4] = ["hunger", "thirst", "bladder", "hygiene"];
/// Wiedervorlage vor der Schicht (Notiz 0053): Wer in der Stunde vor dem
/// Aufbruch untätig ist, obwohl ein Bedürfnis spürbar ist
/// (`decision.min_occasion_urgency`), sieht spätestens nach dieser Zeit wieder nach
/// (Herd, Dusche oder Toilette eben noch belegt).
pub const PRE_SHIFT_RECHECK_TICKS: u64 = 5 * SimTime::TICKS_PER_MINUTE;
/// Größe der Auswahl für die gewichtete Zufallswahl.
pub const TOP_CANDIDATES: usize = 3;
/// Höchste Schachtelung von Untertasks in der Schätzung (Kreise lehnt schon
/// `city_content` ab; das ist nur eine Absicherung).
const MAX_SUBTASK_DEPTH: u8 = 8;
/// Kandidaten pro Eintrag im [`DecisionLog`].
pub const LOG_TOP: usize = 5;
/// Einträge im Ringpuffer des [`DecisionLog`].
pub const LOG_CAPACITY: usize = 16;
/// Zuletzt besuchte Orte in [`KnownPlaces`].
pub const RECENT_PLACES: usize = 8;

/// Eigener Zufallsstrom für die Persönlichkeit, damit sie den `AgentRng`
/// nicht verbraucht (ASCII „personal“).
const PERSONALITY_STREAM: u64 = 0x7065_7273_6F6E_616C;

// ---------------------------------------------------------------------------
// Komponenten
// ---------------------------------------------------------------------------

/// Fünf Persönlichkeitsachsen von −1 bis +1 (Projektplan, „Identität und
/// Persönlichkeit“). Gehört zum Zustand.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Personality {
    /// Geselligkeit.
    pub sociability: f32,
    /// Gewissenhaftigkeit.
    pub conscientiousness: f32,
    /// Aktivität.
    pub activity: f32,
    /// Sparsamkeit.
    pub thrift: f32,
    /// Neugier.
    pub curiosity: f32,
}

impl Personality {
    /// Leitet die Persönlichkeit nur aus Welt-Seed und `AgentId` ab
    /// (Dreiecksverteilung: Extremwerte sind seltener als die Mitte).
    pub fn generate(world_seed: u64, id: AgentId) -> Self {
        let mut rng = agent_rng(world_seed ^ PERSONALITY_STREAM, id);
        let mut axis = || unit_f32(&mut rng) + unit_f32(&mut rng) - 1.0;
        Self {
            sociability: axis(),
            conscientiousness: axis(),
            activity: axis(),
            thrift: axis(),
            curiosity: axis(),
        }
    }

    /// Gewicht `w_b` eines Bedürfnisses (bzw. des Pflichtdrucks) in der Bewertung.
    pub fn need_weight(&self, need: &str) -> f32 {
        let w = match need {
            "social" => 1.0 + 0.4 * self.sociability,
            "fun" => 1.0 + 0.2 * self.activity + 0.2 * self.curiosity,
            "comfort" | "energy" => 1.0 - 0.2 * self.activity,
            "hygiene" => 1.0 + 0.3 * self.conscientiousness,
            DUTY_PRESSURE | HOUSEHOLD_PRESSURE => 1.0 + 0.4 * self.conscientiousness,
            _ => 1.0,
        };
        w.max(0.0)
    }

    /// Vorlieben aus der Persönlichkeit (in M1 nur Sparsamkeit: selbst kochen
    /// statt kaufen). Vorlieben-Tags folgen mit der Bewohner-Generierung (1.10).
    /// `points`: Zuschlag bei voller Ausprägung (`decision.preference_points`).
    pub fn preference(&self, tags: &[String], points: f32) -> f32 {
        let mut bonus = 0.0;
        for tag in tags {
            match tag.as_str() {
                "cook" => bonus += points * self.thrift,
                "shop" => bonus -= points * self.thrift,
                _ => {}
            }
        }
        bonus
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        for v in [
            self.sociability,
            self.conscientiousness,
            self.activity,
            self.thrift,
            self.curiosity,
        ] {
            h.write_f32(v);
        }
    }
}

/// Aktueller Ort eines Agenten. Ohne `Location` hat ein Agent keine
/// Kandidaten (er wartet nur); Bewegung folgt mit #11.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub place: PlaceId,
}

/// Ortswissen: Wohnung und zuletzt besuchte Orte (der Arbeitsplatz steht in
/// `Role`). Unbekannte Orte werden nicht gefunden.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownPlaces {
    pub home: Option<PlaceId>,
    /// Zuletzt besuchte Orte, der neueste zuletzt.
    pub recent: Vec<PlaceId>,
    /// Dauerhaft bekannte Orte, die nicht aus `recent` verdrängt werden
    /// (Läden der eigenen Straße, 1.10). Nach `PlaceId` sortiert.
    pub permanent: Vec<PlaceId>,
}

impl KnownPlaces {
    /// Merkt sich einen besuchten Ort (ohne Duplikate, höchstens [`RECENT_PLACES`]).
    pub fn remember(&mut self, place: PlaceId) {
        if self.home == Some(place) || self.permanent.contains(&place) {
            return;
        }
        self.recent.retain(|&p| p != place);
        self.recent.push(place);
        if self.recent.len() > RECENT_PLACES {
            self.recent.remove(0);
        }
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        hash_option_place(h, self.home);
        h.write_u64(self.recent.len() as u64);
        for p in &self.recent {
            h.write_u64(u64::from(p.raw()));
        }
        h.write_u64(self.permanent.len() as u64);
        for p in &self.permanent {
            h.write_u64(u64::from(p.raw()));
        }
    }
}

/// Besuchsgedächtnis für `LeastRecentlyVisitedPlace` (Issue #79): je Ort der
/// Beginn der letzten Runde dort. Die Komponente entsteht mit dem ersten Besuch;
/// wer keine Runden geht, hat keine. Ein Abbruch nimmt den Besuch nicht zurück.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisitedPlaces(pub BTreeMap<PlaceId, SimTime>);

impl VisitedPlaces {
    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.0.len() as u64);
        for (place, at) in &self.0 {
            h.write_u64(u64::from(place.raw()));
            h.write_u64(at.ticks());
        }
    }
}

/// Schreibt den KI-Zustand eines Agenten in den Hash (ohne [`DecisionLog`]).
pub fn hash_ai_state(
    h: &mut StateHasher,
    personality: Option<&Personality>,
    location: Option<&Location>,
    known: Option<&KnownPlaces>,
    task: Option<&CurrentTask>,
) {
    match personality {
        Some(p) => {
            h.write_u64(1);
            p.hash_into(h);
        }
        None => h.write_u64(0),
    }
    hash_option_place(h, location.map(|l| l.place));
    match known {
        Some(k) => {
            h.write_u64(1);
            k.hash_into(h);
        }
        None => h.write_u64(0),
    }
    match task {
        Some(t) => {
            h.write_u64(1);
            t.hash_into(h);
        }
        None => h.write_u64(0),
    }
}

fn hash_option_place(h: &mut StateHasher, place: Option<PlaceId>) {
    match place {
        Some(p) => {
            h.write_u64(1);
            h.write_u64(u64::from(p.raw()));
        }
        None => h.write_u64(0),
    }
}

// ---------------------------------------------------------------------------
// DecisionLog (Debug-Daten, nicht im Hash)
// ---------------------------------------------------------------------------

/// Warum der Agent entscheidet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DecisionTrigger {
    /// Erste Entscheidung nach dem Spawn.
    #[default]
    Start,
    /// Eine Interaktion ist beendet.
    TaskEnded,
    /// Der aktive Planblock wechselt.
    PlanBlockChanged,
    /// Die Leerlaufzeit ohne passenden Kandidaten ist abgelaufen.
    IdleTimeout,
    /// Der laufende Task wurde abgebrochen (z. B. Ziel unerreichbar).
    TaskAborted,
    /// Der gewählte Slot ging an einen anderen Agenten.
    SlotTaken,
    /// Zeit, zur nächsten Schicht aufzubrechen (Notiz 0013).
    ShiftDeparture,
    /// Ein Ereignis hat den laufenden Task unterbrochen (Issue #48).
    Interrupted,
    /// Ein Ereignis wurde zugestellt, während der Agent untätig war.
    EventReceived,
}

/// Stufe, auf der ein Kandidat gefunden wurde.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CandidateTier {
    CurrentRoom,
    Building,
    KnownPlace,
}

/// Teilscore eines Bedürfnisses: `weight · urgency · gain`.
#[derive(Clone, Debug, PartialEq)]
pub struct NeedTerm {
    pub need: String,
    pub value: f32,
    pub urgency: f32,
    pub weight: f32,
    pub gain: f32,
    pub score: f32,
}

/// Ein bewerteter Kandidat (ein Task) mit allen Teilscores.
///
/// `object_id` bis `place` beschreiben das Ziel des ersten `Interact`-Schritts;
/// bei Ein-Schritt-Tasks ist das die Interaktion selbst (Notiz 0021).
#[derive(Clone, Debug, PartialEq)]
pub struct CandidateScore {
    /// [`ObjectId::NONE`] bei einem losen Gegenstand (Issue #79); lesen über
    /// [`Self::object`].
    pub object_id: ObjectId,
    pub object_entity: Entity,
    pub interaction_id: String,
    /// Slot des Agenten in der Interaktion (`tasks::actor_slot`; bei einem
    /// Akteur dessen Slot); Schlüssel der Reservierung.
    pub slot: String,
    /// Gegenstand als Ziel statt eines Slots.
    pub item: Option<ItemId>,
    pub place: PlaceId,
    pub tier: CandidateTier,
    /// Summe der Wege über alle Schrittorte (`PlaceIndex::route`).
    pub route_ticks: u64,
    pub is_staff: bool,
    pub need_terms: Vec<NeedTerm>,
    /// Beitrag des Pflichtdrucks (nur Pflichtaufgaben der eigenen Rolle).
    pub duty: f32,
    pub route_cost: f32,
    /// Geldkosten: Preis im Verhältnis zur Haushaltskasse, gewichtet mit
    /// Sparsamkeit (`economy::money_cost`). Ohne Preis 0.
    pub money_cost: f32,
    pub plan_penalty: f32,
    /// Bonus für die Hauptaufgabe des Planblocks (Schlaf in der Schlafenszeit).
    pub plan_bonus: f32,
    pub preference: f32,
    pub total: f32,
    /// Task-ID; bei Ein-Schritt-Tasks die Interaktions-ID.
    pub task_id: String,
    /// Bindings zum Start (`bind_at_start`; bei Ein-Schritt-Tasks das Objekt).
    pub bindings: BTreeMap<String, Binding>,
    /// Weg zum Slot, um den in der Aktionswahl konkurriert wird: nur wenn der
    /// erste Schritt ein `Interact` auf oberster Ebene ist. Sonst konkurriert
    /// der Task um keinen Slot; sein erstes Ziel bestimmt die Ausführung.
    pub claim_route_ticks: Option<u64>,
    /// Geschätzte Ankunft am Ort des letzten Schritts mit Ort.
    pub last_arrival: SimTime,
    /// Erwartete Dauer: Wege plus erwartete Schrittdauern plus geschätzte
    /// Wartezeit in Warteschlangen (Länge mal mittlere Bediendauer).
    pub duration_ticks: u64,
    /// Malus nach einem Abbruch desselben Tasks ([`ABORT_PENALTY`]).
    pub abort_penalty: f32,
    /// Bonus eines Ereignis-Kandidaten
    /// (`decision.event_points_per_priority` mal Priorität); sonst 0.
    pub event_bonus: f32,
    /// Ruf, auf den dieser Kandidat antwortet (Ereignis-Kandidat, Issue
    /// #48); sonst `None`.
    pub event: Option<CallKey>,
    /// Einfluss der Status-Effekte (Issue #57): Zuschlag auf die Summe der
    /// `need_terms`, `(Faktor − 1) · Summe`. Ohne passenden Effekt 0.
    pub status_bonus: f32,
    /// Nur der Slot fehlt noch; ab dann lohnt ein neuer Blick
    /// (`tasks::slot_free_for`): Ist er belegt, ist er dann frei; ist er
    /// reserviert, steht dann fest, wann er es wird. Fällt die Wahl darauf,
    /// wartet der Agent bis dahin (`await_busy`).
    pub free_at: Option<SimTime>,
}

impl CandidateScore {
    /// Objekt des Ziels; `None` bei einem losen Gegenstand.
    pub fn object(&self) -> Option<ObjectId> {
        (self.object_id != ObjectId::NONE).then_some(self.object_id)
    }
}

/// Ergebnis einer Entscheidung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecisionOutcome {
    /// Interaktion im aktuellen Raum gestartet, endet bei `ends_at`.
    Started { ends_at: SimTime },
    /// Unterwegs zum Ziel, Ankunft bei `arrival`.
    Travelling { arrival: SimTime },
    /// Kein Weg zum Ziel (die Bewertung schließt das normalerweise aus).
    Unreachable,
    /// Slot ging im selben Tick an einen anderen Agenten (frühere Ankunft oder
    /// bei Gleichstand kleinere `AgentId`), oder der Start scheiterte.
    SlotTaken,
    /// Kein Kandidat mit positivem Score, oder die Wahl fiel auf ein noch
    /// belegtes Objekt ([`CandidateScore::free_at`]).
    Idle,
    /// Ein `Wait`-Schritt wartet höchstens bis `until`.
    Waiting { until: SimTime },
    /// Alle Schritte waren sofort erledigt.
    Completed,
    /// Nach sofort erledigten Schritten abgebrochen.
    Aborted(AbortReason),
    /// Am Slot einer Mehrpersonen-Interaktion im aktuellen Raum; gewartet
    /// wird höchstens bis `until` auf die übrigen Akteure (Issue #48).
    AwaitingPartners { until: SimTime },
    /// In eine Warteschlange am aktuellen Ort eingereiht; Ungeduldsgrenze
    /// `until` (Issue #48).
    Queued { until: SimTime },
    /// Ein anderes Mitglied hat die Haushaltsaufgabe im selben Tick
    /// gewonnen (frühere Ankunft oder bei Gleichstand kleinere `AgentId`,
    /// Issue #52); Neuwahl im Folgetick.
    ChoreTaken,
}

/// Die Werte aus `balance.ron` (`decision`), die [`selection_pool`] braucht.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PoolRules {
    pub min_share_of_best: f32,
    pub critical_thirst: f32,
    pub pre_shift_min_gain: f32,
}

impl From<&DecisionBalance> for PoolRules {
    fn from(rules: &DecisionBalance) -> Self {
        Self {
            min_share_of_best: rules.min_share_of_best,
            critical_thirst: rules.critical_thirst,
            pre_shift_min_gain: rules.pre_shift_min_gain,
        }
    }
}

/// Ein Eintrag im [`DecisionLog`].
#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    pub at: SimTime,
    pub trigger: DecisionTrigger,
    pub block: Option<(BlockKind, BlockHardness)>,
    /// Die besten [`LOG_TOP`] Kandidaten, absteigend nach Score, je Task nur
    /// die beste Instanz (`distinct_candidates`, Notiz 0030).
    pub candidates: Vec<CandidateScore>,
    /// Anzahl aller bewerteten Kandidaten, vor dem Zusammenfassen.
    pub considered: usize,
    /// Index des gewählten Kandidaten in `candidates`.
    pub chosen: Option<usize>,
    /// Task, den die Simulation ohne Bewertung beim Namen begonnen hat: `shop.leave`
    /// (Issue #51) oder ein Gang in der Freizeit (`pastime.*`, Issue #246).
    pub forced: Option<String>,
    /// Zufallswurf in `[0, 1)` der gewichteten Auswahl.
    pub roll: Option<f64>,
    /// Regeln der Auswahl bei dieser Wahl, damit das Protokoll seinen
    /// Auswahlpool ohne Welt nachrechnen kann.
    pub pool_rules: PoolRules,
    pub outcome: DecisionOutcome,
    pub next_wake: SimTime,
}

impl Decision {
    pub fn chosen_candidate(&self) -> Option<&CandidateScore> {
        self.chosen.and_then(|i| self.candidates.get(i))
    }

    /// Kandidat, auf den der Wurf fiel, dessen Slot aber noch nicht frei ist
    /// ([`CandidateScore::free_at`]): Der Agent wartet untätig darauf.
    pub fn awaited_candidate(&self) -> Option<&CandidateScore> {
        // Der Auswahlpool steht vollständig im Protokoll.
        const { assert!(TOP_CANDIDATES <= LOG_TOP) };
        let roll = self.roll.filter(|_| self.chosen.is_none())?;
        let pool = selection_pool(&self.candidates, &self.pool_rules);
        let picked = (!pool.is_empty()).then(|| weighted_pick(&self.candidates, &pool, roll))?;
        Some(&self.candidates[picked]).filter(|c| c.free_at.is_some())
    }

    /// Anteil jedes protokollierten Kandidaten an der gewichteten Auswahl
    /// (gleiche Reihenfolge wie `candidates`): Score geteilt durch die Summe
    /// des Auswahlpools, außerhalb des Pools `0`. Für Monitor und Tests.
    pub fn selection_shares(&self) -> Vec<f64> {
        let pool = selection_pool(&self.candidates, &self.pool_rules);
        let sum: f64 = pool
            .iter()
            .map(|&i| f64::from(self.candidates[i].total))
            .sum();
        (0..self.candidates.len())
            .map(|i| {
                if sum > 0.0 && pool.contains(&i) {
                    f64::from(self.candidates[i].total) / sum
                } else {
                    0.0
                }
            })
            .collect()
    }
}

/// Ringpuffer der letzten Entscheidungen eines Agenten. Debug-Daten: gehen
/// weder in den Zustands-Hash noch in den Speicherstand.
#[derive(Component, Clone, Debug, Default)]
pub struct DecisionLog {
    pub entries: VecDeque<Decision>,
    /// Auslöser der nächsten Entscheidung (nur für das Protokoll).
    pub(crate) next_trigger: DecisionTrigger,
}

impl DecisionLog {
    pub fn latest(&self) -> Option<&Decision> {
        self.entries.back()
    }

    fn push(&mut self, decision: Decision) {
        if self.entries.len() == LOG_CAPACITY {
            self.entries.pop_front();
        }
        self.entries.push_back(decision);
    }
}

/// Schaltet das Füllen der [`DecisionLog`]s ein (Monitor, Tests). Ändert keine
/// Entscheidung.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct DecisionLogging(pub bool);

// ---------------------------------------------------------------------------
// Ressourcen
// ---------------------------------------------------------------------------

/// Gewichte und Schwellen der Bewertung aus `balance.ron` (Abschnitt
/// `decision`, Notiz 0048). Konfiguration, nicht im Hash.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct DecisionRules(pub DecisionBalance);

impl DecisionRules {
    pub fn from_registry(registry: &Registry) -> Self {
        Self(registry.balance.decision)
    }

    /// So lange ist ein abgebrochener Task gesperrt, in Ticks.
    pub fn abort_cooldown_ticks(&self) -> u64 {
        u64::from(self.0.abort_cooldown_minutes) * SimTime::TICKS_PER_MINUTE
    }
}

/// Dringlichkeitskurven aller Bedürfnisse aus der Registry.
#[derive(Resource, Clone, Debug, Default)]
pub struct NeedCurves(pub BTreeMap<String, NeedDef>);

impl NeedCurves {
    pub fn from_registry(registry: &Registry) -> Self {
        Self(registry.needs.clone())
    }
}

/// Gruppiert die Orte eines Viertels nach dem Schlüssel `select` (Einheit
/// oder Gebäude) und trägt je Ort die aufsteigende Liste seiner Gruppe ein.
/// Orte ohne Schlüssel bekommen keinen Eintrag.
fn group_places(
    layout: &DistrictLayout,
    select: impl Fn(&PlaceMeta) -> Option<&String>,
    out: &mut BTreeMap<PlaceId, Vec<PlaceId>>,
) {
    let mut groups: BTreeMap<&String, Vec<PlaceId>> = BTreeMap::new();
    for &place in layout.place_ids().values() {
        if let Some(key) = layout.place_meta(place).and_then(&select) {
            groups.entry(key).or_default().push(place);
        }
    }
    for mut places in groups.into_values() {
        places.sort_unstable();
        for &place in &places {
            out.insert(place, places.clone());
        }
    }
}

/// Alle Viertel-Layouts mit Zuordnung `PlaceId` → Viertel, für Metadaten,
/// Zugang und Wegsuche.
///
/// Orte, die zu keinem Viertel gehören (z. B. in Tests ohne Viertel), gelten
/// als frei zugänglich und sind nur vom selben Ort aus erreichbar.
#[derive(Resource, Clone, Debug, Default)]
pub struct PlaceIndex {
    /// Viertel aufsteigend nach ID.
    layouts: Vec<(String, DistrictLayout)>,
    /// Je `PlaceId` (dicht, Index `PlaceId.0`) das Viertel als Index in
    /// `layouts` und die Metadaten des Orts daraus (Issue #88: vorher zwei
    /// `BTreeMap`-Suchen, eine davon über die Viertel-ID, je Zugriff).
    district_of: Vec<Option<(usize, Option<PlaceMeta>)>>,
    /// Orte derselben Einheit je Ort, aufsteigend; nur Orte mit Einheit.
    /// Einmal beim Aufbau gerechnet: [`Self::places_in_unit`] läuft in jeder
    /// Bewertung mehrfach (Profil #52: vorher rund 15 % der Rechenzeit).
    unit_places: BTreeMap<PlaceId, Vec<PlaceId>>,
    /// Orte desselben Gebäudes je Ort, aufsteigend; nur Orte mit Gebäude.
    building_places: BTreeMap<PlaceId, Vec<PlaceId>>,
    /// Orte je Raumtyp, aufsteigend, je Viertel (Index wie `layouts`).
    /// Einmal beim Aufbau gerechnet: [`Self::places_of_kind`] läuft in den
    /// Haushaltsaufgaben in fast jedem Tick (Profil #88).
    kind_places: Vec<BTreeMap<String, Vec<PlaceId>>>,
}

impl PlaceIndex {
    pub fn from_registry(registry: &Registry) -> Self {
        let mut index = Self::default();
        for id in registry.districts().keys() {
            if let Some(layout) = registry.district_layout(id) {
                let district = index.layouts.len();
                for &place in layout.place_ids().values() {
                    let slot = place.0 as usize;
                    if index.district_of.len() <= slot {
                        index.district_of.resize(slot + 1, None);
                    }
                    index.district_of[slot] = Some((district, layout.place_meta(place).cloned()));
                }
                group_places(layout, |m| m.unit_id.as_ref(), &mut index.unit_places);
                group_places(
                    layout,
                    |m| m.building_id.as_ref(),
                    &mut index.building_places,
                );
                let mut kinds: BTreeMap<String, Vec<PlaceId>> = BTreeMap::new();
                for &place in layout.place_ids().values() {
                    if let Some(meta) = layout.place_meta(place) {
                        kinds.entry(meta.kind.clone()).or_default().push(place);
                    }
                }
                for places in kinds.values_mut() {
                    places.sort_unstable();
                }
                index.kind_places.push(kinds);
                index.layouts.push((id.clone(), layout.clone()));
            }
        }
        index
    }

    /// Viertel von `place` als Index in `layouts` mit den Metadaten.
    fn entry(&self, place: PlaceId) -> Option<&(usize, Option<PlaceMeta>)> {
        self.district_of.get(place.0 as usize)?.as_ref()
    }

    fn district_index(&self, place: PlaceId) -> Option<usize> {
        self.entry(place).map(|&(district, _)| district)
    }

    pub(crate) fn layout_of(&self, place: PlaceId) -> Option<&DistrictLayout> {
        self.district_index(place).map(|d| &self.layouts[d].1)
    }

    /// `PlaceId` zu einer stabilen Orts-ID (erstes Viertel, das sie kennt).
    pub fn place_id(&self, key: &str) -> Option<PlaceId> {
        self.layouts.iter().find_map(|(_, l)| l.place_id(key))
    }

    pub fn meta(&self, place: PlaceId) -> Option<&PlaceMeta> {
        self.entry(place)?.1.as_ref()
    }

    /// ID des Viertels von `place` (Issue #54: der Handwerksbetrieb arbeitet
    /// je Viertel).
    pub fn district_id(&self, place: PlaceId) -> Option<&str> {
        self.district_index(place)
            .map(|d| self.layouts[d].0.as_str())
    }

    /// Alle Orte des Viertels von `place` (mit ihm selbst), nach `PlaceId`.
    pub(crate) fn district_places(&self, place: PlaceId) -> impl Iterator<Item = &PlaceMeta> {
        let district = self.district_index(place);
        let entries = self.district_of.iter().flatten();
        entries
            .filter(move |(d, _)| Some(*d) == district)
            .filter_map(|(_, meta)| meta.as_ref())
    }

    /// Zugang nach den Regeln des Viertels; Orte ohne Viertel sind frei.
    pub fn can_enter(&self, place: PlaceId, ctx: &AccessContext) -> bool {
        match self.layout_of(place) {
            Some(layout) => layout.can_enter(place, ctx),
            None => true,
        }
    }

    /// Wie [`Self::can_enter`], aber unter den Umständen `entry`.
    pub(crate) fn can_enter_as(&self, place: PlaceId, ctx: &AccessContext, entry: Entry) -> bool {
        match self.layout_of(place) {
            Some(layout) => layout.can_enter_as(place, ctx, entry),
            None => true,
        }
    }

    /// Reisezeit in Ticks oder `None`, wenn `to` von `from` aus nicht
    /// erreichbar ist. Öffnungszeiten unterwegs werden nicht geprüft (nur am
    /// Ziel bei Ankunft, siehe `score_agent`).
    pub fn route_ticks(&self, from: PlaceId, to: PlaceId, ctx: &AccessContext) -> Option<u64> {
        self.route(from, to, ctx).map(|r| r.cost_ticks)
    }

    /// Reisezeit von `from` nach `to` bei Abfahrt `depart`, wenn `to`
    /// erreichbar und bei Ankunft (`depart` plus Weg) zugänglich ist. Die
    /// gemeinsame Prüfung von Bewertung (Schätzung, Objektwahl,
    /// Binding-Quellen) und Ausführung (`FirstOf`): So wählen beide dieselbe
    /// Alternative.
    pub fn route_ticks_on_arrival(
        &self,
        from: PlaceId,
        to: PlaceId,
        depart: SimTime,
        ctx: &AccessContext,
    ) -> Option<u64> {
        let route = self.route_ticks(from, to, ctx)?;
        self.admits_on_arrival(from, to, depart + route, ctx)
            .then_some(route)
    }

    /// Zugang zu `to` bei Ankunft `arrival` auf dem Weg von `from`, der
    /// zweite Teil von [`Self::route_ticks_on_arrival`].
    fn admits_on_arrival(
        &self,
        from: PlaceId,
        to: PlaceId,
        arrival: SimTime,
        ctx: &AccessContext,
    ) -> bool {
        // Betreten von `from` aus (Issue #51): Wer schon in der Einheit
        // steht, erreicht ihre Orte als Weg ohne Uhr; von außen gilt der
        // letzte Einlass. Ob dort etwas Neues beginnen darf, prüfen die
        // Stellen mit `AccessPurpose::Activity`.
        let at_arrival = Entry {
            time: Some(arrival),
            inside: Some(from),
            purpose: AccessPurpose::Move,
        };
        self.can_enter_as(to, ctx, at_arrival)
    }

    /// Wie [`Self::route_ticks`], aber über die Suchen in `memo` (Issue #88).
    fn route_ticks_in(&self, memo: &RouteMemo, from: PlaceId, to: PlaceId) -> Option<u64> {
        if from == to {
            return Some(0);
        }
        let a = self.district_index(from)?;
        let b = self.district_index(to)?;
        if a != b {
            return None;
        }
        let mut searches = memo.searches.borrow_mut();
        let search = searches
            .entry(from)
            .or_insert_with(|| CostSearch::new(from));
        self.layouts[a].1.route_cost(search, to, &memo.access)
    }

    /// Weg von `from` nach `to` (einschließlich beider) unter den statischen
    /// Zugangsregeln und Sperren aus `ctx`. Dieselbe Funktion nutzen Bewertung
    /// und Ausführung, damit die geschätzte und die tatsächliche Ankunft
    /// übereinstimmen.
    pub fn route(&self, from: PlaceId, to: PlaceId, ctx: &AccessContext) -> Option<Route> {
        if from == to {
            return Some(Route {
                places: vec![from],
                cost_ticks: 0,
            });
        }
        let a = self.district_index(from)?;
        let b = self.district_index(to)?;
        if a != b {
            return None;
        }
        // Ohne Öffnungszeiten, wie mit [`static_access`].
        let layout = &self.layouts[a].1;
        layout.graph().find_route(from, to, |edge_from, edge| {
            let entry = Entry {
                time: None,
                inside: Some(edge_from),
                purpose: ctx.purpose,
            };
            layout.can_enter_as(edge.to, ctx, entry)
        })
    }

    /// Kosten der günstigsten erlaubten Kante `from → to`. Entlang einer
    /// Route aus [`Self::route`] ergibt die Summe genau `Route::cost_ticks`.
    pub fn leg_ticks(&self, from: PlaceId, to: PlaceId, ctx: &AccessContext) -> Option<u64> {
        let layout = self.layout_of(from)?;
        let entry = Entry {
            time: None,
            inside: ctx.inside,
            purpose: ctx.purpose,
        };
        if !layout.can_enter_as(to, ctx, entry) {
            return None;
        }
        self.edge_ticks(from, to)
    }

    /// Kosten der günstigsten Kante `from → to` ohne Zugangsprüfung. Für
    /// jemanden, der schon unterwegs ist: Der Ort kann inzwischen
    /// abgeschlossen sein.
    pub(crate) fn edge_ticks(&self, from: PlaceId, to: PlaceId) -> Option<u64> {
        self.layout_of(from)?
            .graph()
            .neighbors(from)
            .iter()
            .filter(|e| e.to == to)
            .map(|e| e.cost_ticks)
            .min()
    }

    /// Alle Orte im selben Gebäude.
    pub fn places_in_building(&self, place: PlaceId) -> Vec<PlaceId> {
        self.building_places
            .get(&place)
            .cloned()
            .unwrap_or_default()
    }

    /// Alle Orte aller Viertel, aufsteigend nach `PlaceId`.
    pub fn places(&self) -> impl Iterator<Item = PlaceId> + '_ {
        self.district_of
            .iter()
            .enumerate()
            .filter(|(_, e)| e.is_some())
            .map(|(i, _)| PlaceId(i as u32))
    }

    /// Alle Orte mit einem der Raumtypen `kinds` im Viertel von `near`,
    /// aufsteigend nach `PlaceId` (Haushaltsaufgaben, Issue #52). Leer, wenn
    /// `near` zu keinem Viertel gehört.
    pub fn places_of_kind(&self, near: PlaceId, kinds: &[String]) -> Vec<PlaceId> {
        let Some(district) = self.district_index(near) else {
            return Vec::new();
        };
        let by_kind = &self.kind_places[district];
        let mut out: Vec<PlaceId> = kinds
            .iter()
            .filter_map(|kind| by_kind.get(kind))
            .flatten()
            .copied()
            .collect();
        out.sort_unstable();
        // Ein Raumtyp kann in `kinds` doppelt stehen, ein Ort zählt einmal.
        out.dedup();
        out
    }

    /// Alle Orte in derselben Einheit (Wohnung, Laden) oder nur `place` selbst.
    pub fn places_in_unit(&self, place: PlaceId) -> Vec<PlaceId> {
        self.unit_of(&place).to_vec()
    }

    /// [`Self::places_in_unit`] ohne Kopie.
    pub(crate) fn unit_of<'a>(&'a self, place: &'a PlaceId) -> &'a [PlaceId] {
        self.unit_places
            .get(place)
            .map_or(std::slice::from_ref(place), Vec::as_slice)
    }

    /// Ausgänge der Einheit von `place` (Issue #51, Entwurf 7.3, K8): Orte
    /// außerhalb der Einheit, die über eine Kante von einem ihrer Orte
    /// erreichbar sind, aufsteigend nach `PlaceId`. Leer, wenn `place` zu
    /// keiner Einheit gehört. Ob ein Agent einen Ausgang erreicht, prüft der
    /// Aufrufer mit [`Self::route`].
    pub fn unit_exits(&self, place: PlaceId) -> Vec<PlaceId> {
        let Some(layout) = self.layout_of(place) else {
            return Vec::new();
        };
        let unit = self.unit_places.get(&place).map_or(&[][..], Vec::as_slice);
        let mut exits: Vec<PlaceId> = unit
            .iter()
            .flat_map(|&p| layout.graph().neighbors(p))
            .map(|edge| edge.to)
            .filter(|to| !unit.contains(to))
            .collect();
        exits.sort_unstable();
        exits.dedup();
        exits
    }
}

/// Gedächtnis der Wegkosten einer Bewertung (Issue #88): je Startort eine
/// schrittweise Suche ([`CostSearch`]). Gilt nur für den Zugangskontext, mit
/// dem es angelegt wurde, und lebt nur so lange wie die Bewertung (die Welt
/// ändert sich darin nicht). Abgeleitet, nie Teil des Zustands.
#[derive(Debug)]
pub(crate) struct RouteMemo {
    /// Der statische Teil des Kontexts ([`static_access`]), mit dem
    /// [`PlaceIndex::route`] sucht.
    access: AccessContext,
    searches: RefCell<BTreeMap<PlaceId, CostSearch>>,
}

impl RouteMemo {
    pub(crate) fn new(access: &AccessContext) -> Self {
        Self {
            access: static_access(access),
            searches: RefCell::default(),
        }
    }
}

/// Wegzeiten unter dem Zugangskontext `access`, wahlweise über ein
/// [`RouteMemo`] desselben Kontexts (Bewertung, Issue #88) oder direkt
/// (Ausführung). Beides liefert dieselben Werte wie
/// [`PlaceIndex::route_ticks`] und [`PlaceIndex::route_ticks_on_arrival`].
#[derive(Clone, Copy)]
pub(crate) struct Routes<'a> {
    pub places: &'a PlaceIndex,
    pub access: &'a AccessContext,
    memo: Option<&'a RouteMemo>,
}

impl<'a> Routes<'a> {
    /// Ohne Gedächtnis: jede Anfrage eine eigene Suche.
    pub(crate) fn direct(places: &'a PlaceIndex, access: &'a AccessContext) -> Self {
        Self {
            places,
            access,
            memo: None,
        }
    }

    /// Mit Gedächtnis; `memo` muss mit genau `access` angelegt sein.
    fn with_memo(places: &'a PlaceIndex, access: &'a AccessContext, memo: &'a RouteMemo) -> Self {
        Self {
            places,
            access,
            memo: Some(memo),
        }
    }

    /// [`PlaceIndex::route_ticks`].
    pub(crate) fn ticks(&self, from: PlaceId, to: PlaceId) -> Option<u64> {
        match self.memo {
            Some(memo) => self.places.route_ticks_in(memo, from, to),
            None => self.places.route_ticks(from, to, self.access),
        }
    }

    /// [`PlaceIndex::route_ticks_on_arrival`].
    pub(crate) fn ticks_on_arrival(
        &self,
        from: PlaceId,
        to: PlaceId,
        depart: SimTime,
    ) -> Option<u64> {
        let route = self.ticks(from, to)?;
        self.places
            .admits_on_arrival(from, to, depart + route, self.access)
            .then_some(route)
    }
}

// ---------------------------------------------------------------------------
// Phase 1: Kandidaten sammeln, filtern, bewerten (nur lesend)
// ---------------------------------------------------------------------------

/// Bewertung eines Agenten für einen Tick.
struct Evaluation {
    id: AgentId,
    entity: Entity,
    /// Läuft gerade eine Interaktion, entscheidet der Agent nicht.
    busy_until: Option<SimTime>,
    /// Unterwegs oder wartend: Die Ausführung (`execution::advance_tasks`) ist
    /// am Zug.
    executing: bool,
    /// Zugangskontext für den Start des gewählten Tasks.
    access: AccessContext,
    /// Der Spieler wählt selbst, solange er sich steuert (`player::by_hand`).
    by_hand: bool,
    /// Alle gültigen Kandidaten, absteigend nach Score (stabil sortiert).
    candidates: Vec<CandidateScore>,
    block: Option<(BlockKind, BlockHardness)>,
    /// Ende des aktiven Planblocks (nächster Auslöser „Planblock wechselt“).
    block_end: Option<SimTime>,
    /// Kommender Aufbruch zur Schicht (nächster Auslöser „Aufbruch“).
    departure: Option<SimTime>,
    /// Zugestellte Ereignisse, deren Kandidat ungültig ist: `apply_pick`
    /// lehnt sie ab (Issue #48).
    declines: Vec<CallKey>,
    /// In der Morgenroutine: Das früheste belegte Objekt, auf das zu warten
    /// sich lohnt, wird frei ([`await_busy`]).
    slot_free_at: Option<SimTime>,
    /// Vor der Schicht ist noch ein Bedürfnis spürbar (Notiz 0053): Untätige
    /// sehen nach [`PRE_SHIFT_RECHECK_TICKS`] wieder nach.
    pre_shift_recheck: bool,
    /// Task, den die Simulation ohne Bewertung startet: `shop.leave`, wenn
    /// der Laden für Anwesende geschlossen hat (Issue #51, Entwurf 7.3).
    forced: Option<TaskChoice>,
}

/// Was die Bewertung über den Agenten wissen muss.
struct AgentView<'a> {
    id: AgentId,
    now: SimTime,
    /// Gewichte und Schwellen der Bewertung.
    decision: &'a DecisionBalance,
    needs: Needs,
    personality: Personality,
    location: Option<PlaceId>,
    known: Option<&'a KnownPlaces>,
    visited: Option<&'a VisitedPlaces>,
    role: Option<(&'a Role, &'a RoleDef)>,
    /// Die Rolle, soweit sie jetzt Personalrechte gibt ([`staff_role`]).
    staff_role: Option<(&'a Role, &'a RoleDef)>,
    block: Option<(&'a PlanBlock, SimTime)>,
    /// Nächster Schichtbeginn ([`DayPlans::next_shift_start`]).
    next_shift: Option<SimTime>,
    /// Aufbruch zur nächsten Schicht von hier: Schichtbeginn minus Weg zum
    /// Arbeitsplatz und [`DUTY_LEAD_TICKS`] (Notiz 0013).
    departure: Option<SimTime>,
    /// Planmäßige Weckzeit, solange Schlafenszeit ist
    /// ([`DayPlans::bedtime_end`], Notiz 0014).
    bedtime_end: Option<SimTime>,
    access: AccessContext,
    /// Wegkosten dieser Bewertung unter `access` (Issue #88).
    route_memo: RouteMemo,
    /// Malus nach Abbrüchen.
    penalties: Option<&'a TaskPenalties>,
    /// Stand der Haushaltskasse (Geldkosten, `MoneyAtLeast`).
    money: Option<Money>,
    /// Haushaltskasse (Eigentümer eigener Ware, Issue #49).
    household: Option<AccountId>,
    /// Mitglieder des Haushalts (Issue #52), 0 ohne Haushalt.
    members: u32,
    /// Fehlmenge bis zum Ziel der aktiven Haushaltsaufgabe
    /// (`household::pantry_need`), 0 ohne aktive Aufgabe.
    pantry_need: u32,
    /// Portionen, die ihm die Tafel höchstens gibt (`household::food_bank_need_of`).
    food_bank_need: u32,
    /// Hat sein Haushalt eine Wohnung? `None` ohne Haushalt.
    housed: Option<bool>,
    /// Schuldet sein Haushalt Miete (`rent::owes_rent`)?
    owes_rent: bool,
    /// Haushalt des Agenten (Issue #52; Haushaltsaufgaben).
    household_id: Option<HouseholdId>,
    /// Eigene Zutaten des Haushalts (`household::pantry_stock`), einmal je
    /// Bewertung gelesen; 0, solange der Content keinen Vorrat braucht
    /// (`ChoreRules::tracks_pantry`).
    pantry_stock: u32,
    /// Echte Tasche zum Bewertungszeitpunkt, einmal je Bewertung gelesen
    /// (Issue #49). Start der virtuellen Tasche der Schätzung
    /// ([`TaskEstimate::held`], Entwurf 6.1).
    carried: Vec<HeldGoods>,
    /// Tragkapazität (Issue #79).
    capacity: CarryCapacity,
    /// Abbauraten des Agenten mit seinen Modifikatoren (Raumklima, Notiz 0023).
    rates: Cow<'a, NeedRates>,
    /// Rechte am Objekt aus dem eigenen Auftrag (Issue #54).
    rights: ActorRights,
    /// Laufende Status-Effekte (`HasStatus`, Issue #57). Die Schätzung
    /// zusammengesetzter Tasks rechnet mit diesem Stand; ein `SetStatus` in
    /// einem früheren Schritt sieht sie nicht voraus.
    statuses: Vec<String>,
    /// Faktoren auf den Bedürfnisanteil je Tag aus den laufenden
    /// Status-Effekten (`status::utility_factors`), leer ohne Effekt.
    status_factors: BTreeMap<String, f32>,
    /// Eigener Auftrag (Assigned oder Underway, Issue #54).
    job: Option<crate::craft::JobView>,
    /// Orte der Einheit des eigenen Auftrags (`craft::job_places`,
    /// aufsteigend), über `access.unlocked_places` freigegeben (Entwurf
    /// 1.9). Meist leer.
    job_places: Vec<PlaceId>,
    /// `access` ohne die Freigabe aus dem Auftrag; nur mit `job_places`
    /// gesetzt. An Auftragsorten prüft die Kandidatensuche Aktivitäten
    /// gegen diesen Kontext (Entwurf 1.9, Kritik 1 I6).
    access_without_job: Option<AccessContext>,
    /// Muss er vor seinem Auszug rechtzeitig zu Hause sein (Notiz 0080)?
    home_by: Option<HomeBy>,
}

impl AgentView<'_> {
    /// Warensicht für den Vertrag mit Kassenstand `balance` (Issue #49).
    fn goods(&self, balance: Option<Money>) -> ActorGoods<'_> {
        ActorGoods {
            agent: self.id,
            household: self.household.as_ref(),
            balance,
            held: &self.carried,
            capacity: self.capacity,
            members: self.members,
            pantry_need: self.pantry_need,
            food_bank_need: self.food_bank_need,
            housed: self.housed,
            rights: self.rights,
            statuses: &self.statuses,
        }
    }

    /// Pflicht der eigenen Rolle: ein Tag aus `duty_tags`.
    fn is_duty(&self, tags: &[String]) -> bool {
        self.role
            .is_some_and(|(_, def)| tags.iter().any(|t| def.duty_tags.contains(t)))
    }

    /// Verlangt eine der Bedingungen die eigene Rolle (`HasRole`)?
    fn has_own_role_condition(&self, conditions: &[TaskCondition]) -> bool {
        self.role.is_some_and(|(role, _)| {
            let own =
                |c: &TaskCondition| matches!(c, TaskCondition::HasRole(id) if *id == role.role_id);
            conditions.iter().any(own)
        })
    }

    /// Malus für `task` nach einem Abbruch (0, wenn keiner gilt).
    fn abort_penalty(&self, task: &str) -> f32 {
        if self.penalties.is_some_and(|p| p.active(task, self.now)) {
            ABORT_PENALTY
        } else {
            0.0
        }
    }

    /// Endet etwas erst bei `end`, verpasst der Agent den Aufbruch zur
    /// nächsten Schicht. Ohne bekannten Weg zählt der Schichtbeginn.
    fn must_leave_before(&self, end: SimTime) -> bool {
        self.departure
            .or(self.next_shift)
            .is_some_and(|leave| end > leave)
    }

    /// Käme er von `place`, wo er spätestens um `end` fertig ist, nicht mehr rechtzeitig zum
    /// Auszug nach Hause? Die Schicht am Tag davor ist ausgenommen.
    fn misses_moving_out(&self, places: &PlaceIndex, place: PlaceId, end: SimTime) -> bool {
        self.home_by.is_some_and(|by| {
            !self.in_hard_work_block() && by.is_missed(places, &self.routes(places), place, end)
        })
    }

    /// In der Schicht: harter Arbeitsblock.
    fn in_hard_work_block(&self) -> bool {
        self.block.is_some_and(|(block, _)| {
            block.kind == BlockKind::Work && block.hardness == BlockHardness::Hard
        })
    }

    fn in_morning_routine(&self) -> bool {
        self.block
            .is_some_and(|(block, _)| block.kind == BlockKind::MorningRoutine)
    }

    fn is_staff(&self, places: &PlaceIndex, place: PlaceId) -> bool {
        is_staff_at(places, self.staff_role, place)
    }

    /// Wege unter dem Zugangskontext der Sicht, über ihr Gedächtnis.
    fn routes<'v>(&'v self, places: &'v PlaceIndex) -> Routes<'v> {
        Routes::with_memo(places, &self.access, &self.route_memo)
    }
}

/// Personal an `place`: am eigenen Arbeitsplatz (dieselbe Einheit) oder über
/// die Personalrechte der Rolle.
pub(crate) fn is_staff_at(
    places: &PlaceIndex,
    role: Option<(&Role, &RoleDef)>,
    place: PlaceId,
) -> bool {
    let Some((role, def)) = role else {
        return false;
    };
    if role.workplace == Some(place) {
        return true;
    }
    let meta = places.meta(place);
    let work_unit = role
        .workplace
        .and_then(|w| places.meta(w))
        .and_then(|m| m.unit_id.as_ref());
    if let (Some(meta), Some(work_unit)) = (meta, work_unit)
        && meta.unit_id.as_ref() == Some(work_unit)
    {
        return true;
    }
    meta.is_some_and(|m| {
        def.staff_access.iter().any(|s| {
            // Wie `DistrictLayout::can_enter`: nur stabile IDs, nie der
            // Raumtyp, sonst hätte Personal Rechte in fremden Betrieben
            // desselben Typs.
            *s == m.key || m.unit_id.as_ref() == Some(s) || m.building_id.as_ref() == Some(s)
        })
    })
}

/// Verlangt die Interaktion das Recht, das Objekt zu verändern (`MayModify`,
/// die Reparaturen `repair.*`, Issue #54)? Solche Interaktionen sind keine
/// impliziten Kandidaten, wie Waren-Wechsel (`goods::moves_goods`).
pub(crate) fn modifies_object(interaction: &city_content::Interaction) -> bool {
    interaction
        .conditions
        .iter()
        .any(|c| matches!(c, city_core::rules::Condition::MayModify))
}

/// Zugang ohne Öffnungszeiten (für Wege; Öffnungszeiten zählen erst beim Betreten).
fn static_access(ctx: &AccessContext) -> AccessContext {
    AccessContext {
        time: None,
        ..ctx.clone()
    }
}

/// Rolle eines Agenten mit ihrer Definition: was er tun soll, auch als Vertretung
/// (Notiz 0094). Ob sie jetzt Personalrechte
/// gibt, sagt [`staff_role`].
pub(crate) fn agent_role(world: &World, entity: Entity) -> Option<(&Role, &RoleDef)> {
    crate::business::substitute::current_role(world, entity).and_then(|r| {
        world
            .resource::<RoleCatalog>()
            .roles
            .get(&r.role_id)
            .map(|def| (r, def))
    })
}

/// Zugangskontext eines Agenten aus der Welt (ohne Zeit), betreten von
/// seinem aktuellen Ort aus.
pub(crate) fn agent_access(world: &World, entity: Entity) -> AccessContext {
    let job_places = world
        .get::<crate::components::Agent>(entity)
        .map(|a| crate::craft::job_places(world, a.id))
        .unwrap_or_default();
    access_with(world, entity, &job_places)
}

/// [`agent_access`] ohne die Freigabe aus dem eigenen Auftrag: Sie gilt für Weg und Auftrag,
/// nicht für Aktivitäten ([`admits_activity`]).
pub(crate) fn agent_access_without_job(world: &World, entity: Entity) -> AccessContext {
    access_with(world, entity, &[])
}

fn access_with(world: &World, entity: Entity, job_places: &[PlaceId]) -> AccessContext {
    let mut access = access_context(
        world.resource::<PlaceIndex>(),
        world.resource::<PlaceLocks>(),
        world.resource::<CustomerHoursView>(),
        world.get::<Location>(entity).map(|l| l.place),
        world.get::<KnownPlaces>(entity),
        staff_role(world, entity),
        household::home_lacking_of(world, entity),
        job_places,
    );
    // Der Spieler an seiner Kasse (Notiz 0061).
    if let Some(shop) = crate::player::till::shop_of(world, entity) {
        access.staff_places.insert(shop);
    }
    access
}

/// Personal an `place` (Ausführung; dieselbe Regel wie in der Bewertung).
pub(crate) fn agent_is_staff_at(world: &World, entity: Entity, place: PlaceId) -> bool {
    is_staff_at(
        world.resource::<PlaceIndex>(),
        staff_role(world, entity),
        place,
    ) || crate::player::till::works_at(world, entity, place)
}

/// Löst eine Binding-Quelle vom Ort `here` bei Abfahrt `depart` auf
/// (Notiz 0021). `Home`: die Wohnung. `BestPlaceOfType`: unter den Orten, die
/// der Agent kennt (dieselben Stufen wie die Kandidatensuche), der mit dem
/// kürzesten Weg, der den Raumtyp hat und bei Ankunft zugänglich ist;
/// Gleichstand nach `PlaceId`. `AssignedJob`: das Objekt des eigenen
/// Auftrags `job` (Issue #54), ohne Auftrag nicht auflösbar. `FrontOf`: siehe
/// [`front_of`]. `CarriedGoods` und `StoredGoods`: `own_goods` ([`own_goods`]).
/// `LeastRecentlyVisitedPlace`: siehe [`least_recently_visited`].
#[allow(clippy::too_many_arguments)]
fn resolve_binding_source(
    world: &World,
    routes: &Routes,
    source: &BindingSource,
    here: PlaceId,
    depart: SimTime,
    known: Option<&KnownPlaces>,
    visited: Option<&VisitedPlaces>,
    role: Option<(&Role, &RoleDef)>,
    job: Option<ObjectId>,
    own_goods: &dyn Fn(&BindingSource) -> Option<Binding>,
) -> Option<Binding> {
    let nearest = |kind: &str| {
        best_place_of_type(
            routes,
            &candidate_places_from(routes.places, here, known, role),
            kind,
            here,
            depart,
        )
    };
    match source {
        BindingSource::Home => known.and_then(|k| k.home).map(Binding::Place),
        BindingSource::BestPlaceOfType(kind) => nearest(kind),
        BindingSource::AssignedJob => job.map(Binding::Object),
        BindingSource::FrontOf(kind) => front_of(routes.places, nearest(kind)?),
        BindingSource::CarriedGoods(_) | BindingSource::StoredGoods(_) => own_goods(source),
        BindingSource::LeastRecentlyVisitedPlace(tag) => {
            least_recently_visited(world, routes, visited, tag, here, depart, |_| true)
        }
        BindingSource::DrinkingSpot(tag) => {
            drinking_spot(world, routes, visited, tag, here, depart)
        }
    }
}

/// `DrinkingSpot` (Issue #177): [`least_recently_visited`] unter den Außenorten, an denen
/// Laufkundschaft trinkt.
fn drinking_spot(
    world: &World,
    routes: &Routes,
    visited: Option<&VisitedPlaces>,
    tag: &str,
    here: PlaceId,
    depart: SimTime,
) -> Option<Binding> {
    let spots = crate::business::drinking_spots(world, here);
    let drunk_at = |place| spots.contains(&place);
    least_recently_visited(world, routes, visited, tag, here, depart, drunk_at)
}

/// `LeastRecentlyVisitedPlace` (Issue #79): unter den Orten mit einem Objekt,
/// dessen Typ `tag` trägt, der am längsten nicht besuchte. Nie besuchte gehen
/// vor, bei Gleichstand der kürzere Weg, dann die kleinere `PlaceId`. Nur Orte,
/// die bei Ankunft zugänglich sind: Das hält ihn im eigenen Viertel, und eine
/// gesperrte Zone hält die Runde nicht auf.
fn least_recently_visited(
    world: &World,
    routes: &Routes,
    visited: Option<&VisitedPlaces>,
    tag: &str,
    here: PlaceId,
    depart: SimTime,
    wanted: impl Fn(PlaceId) -> bool,
) -> Option<Binding> {
    // Erst die wenigen Typen mit dem Tag, sonst schlüge jedes Objekt im Viertel seinen nach.
    let types: Vec<&str> = (world.resource::<ObjectCatalog>().objects.values())
        .filter(|def| def.tags.iter().any(|t| t == tag))
        .map(|def| def.id.as_str())
        .collect();
    let tagged = |&(_, entity): &(ObjectId, Entity)| {
        (world.get::<SmartObject>(entity)).is_some_and(|o| types.contains(&o.type_id.as_str()))
    };
    let objects = objects_by_place(world);
    // Wege führen nie in ein anderes Viertel.
    let mut zones: Vec<(Option<SimTime>, PlaceId)> = (routes.places.district_places(here))
        .map(|meta| meta.id)
        .filter(|&place| wanted(place))
        .filter(|place| objects.get(place).is_some_and(|o| o.iter().any(tagged)))
        .map(|place| (visited.and_then(|v| v.0.get(&place).copied()), place))
        .collect();
    zones.sort_unstable();
    // Wege sind teuer. Meist reicht der zum ersten, nur bei gleichem Besuch zählen mehrere.
    zones
        .chunk_by(|a, b| a.0 == b.0)
        .find_map(|same| {
            same.iter()
                .filter_map(|&(_, place)| {
                    let route = routes.ticks_on_arrival(here, place, depart)?;
                    Some((route, place))
                })
                .min()
        })
        .map(|(_, place)| Binding::Place(place))
}

/// `FrontOf` (Issue #79): die Außenzone hinter einem Ausgang der Einheit des
/// Ladens `shop`, bei mehreren die mit der kleinsten `PlaceId`.
fn front_of(places: &PlaceIndex, shop: Binding) -> Option<Binding> {
    let Binding::Place(shop) = shop else {
        return None;
    };
    let outdoor = |p: &PlaceId| {
        places
            .meta(*p)
            .is_some_and(|m| matches!(m.category, PlaceCategory::Outdoor(_)))
    };
    places
        .unit_exits(shop)
        .into_iter()
        .find(outdoor)
        .map(Binding::Place)
}

/// `CarriedGoods` (Issue #79): unter den Waren `held` ein eigener, bezahlter
/// Posten mit dem Warentag `tag`, der mit der kleinsten ID. Erwartete Ware
/// ohne ID kommt zuletzt und nur, wenn die Schätzung sie wiederfindet
/// ([`ItemTarget::estimated`]).
fn carried_goods(
    world: &World,
    held: &[HeldGoods],
    household: Option<&AccountId>,
    tag: &str,
) -> Option<Binding> {
    let catalog = world.resource::<goods::GoodsCatalog>();
    let estimated = held.iter().rposition(|h| h.item.is_none() && h.from_task);
    held.iter()
        .enumerate()
        .filter(|(i, h)| h.item.is_some() || Some(*i) == estimated)
        .filter(|(_, h)| h.is_own(household) && catalog.has_tag(&h.good, tag))
        .map(|(_, h)| h.item.unwrap_or(ItemId::ESTIMATED))
        .min()
        .map(Binding::Item)
}

/// `BestPlaceOfType` über die schon bestimmten Kandidatenorte `candidates`
/// (dieselben wie [`candidate_places_from`] von `here` aus). Erst der
/// Raumtyp, dann der Weg.
fn best_place_of_type(
    routes: &Routes,
    candidates: &[(PlaceId, CandidateTier)],
    kind: &str,
    here: PlaceId,
    depart: SimTime,
) -> Option<Binding> {
    candidates
        .iter()
        .filter(|&&(p, _)| routes.places.meta(p).is_some_and(|m| m.kind == kind))
        .filter_map(|&(p, _)| {
            routes
                .ticks_on_arrival(here, p, depart)
                .map(|route| (route, p))
        })
        .min()
        .map(|(_, p)| Binding::Place(p))
}

/// [`resolve_binding_source`] für die Ausführung (Untertasks), Abfahrt jetzt.
pub(crate) fn resolve_binding_source_in_world(
    world: &World,
    entity: Entity,
    source: &BindingSource,
    here: PlaceId,
    access: &AccessContext,
) -> Option<Binding> {
    resolve_binding_source(
        world,
        &Routes::direct(world.resource::<PlaceIndex>(), access),
        source,
        here,
        world.resource::<Clock>().now,
        world.get::<KnownPlaces>(entity),
        world.get::<VisitedPlaces>(entity),
        agent_role(world, entity),
        world
            .get::<crate::components::Agent>(entity)
            .and_then(|a| crate::craft::commission_of(world, a.id)),
        &|source| {
            let actor = goods::ActorInWorld::of(world, entity, &[])?;
            let known = world.get::<KnownPlaces>(entity);
            own_goods(world, &actor.view(), known, source)
        },
    )
}

/// Posten aus `CarriedGoods` und `StoredGoods`, sonst `None`.
fn own_goods(
    world: &World,
    actor: &ActorGoods,
    known: Option<&KnownPlaces>,
    source: &BindingSource,
) -> Option<Binding> {
    let (household, held) = (actor.household, actor.held);
    match source {
        BindingSource::CarriedGoods(tag) => carried_goods(world, held, household, tag),
        BindingSource::StoredGoods(tag) => {
            let capacity = actor.capacity;
            forage::stored_goods(world, actor.agent, known, household, held, capacity, tag)
        }
        _ => None,
    }
}

/// Bedingungen eines Tasks (`conditions`) beim Kassenstand `money`; `owes_rent`: Der Haushalt
/// schuldet Miete.
fn task_conditions_hold(
    conditions: &[TaskCondition],
    needs: &Needs,
    role: Option<(&Role, &RoleDef)>,
    money: Option<Money>,
    owes_rent: bool,
) -> bool {
    conditions.iter().all(|c| match c {
        TaskCondition::NeedBelow(need, limit) => needs.values.get(need).is_some_and(|v| v < limit),
        TaskCondition::HasRole(id) => role.is_some_and(|(r, _)| r.role_id == *id),
        // Öffnung und Personal bei Ankunft brauchen Bindings und die Uhr der
        // Schätzung; ausgewertet werden sie dort (Issue #49).
        TaskCondition::AdmissionOpenOnArrival(_) | TaskCondition::StaffOnDuty(_) => true,
        TaskCondition::MoneyAtLeast(min) => money_condition_met(*min, money),
        TaskCondition::NoRentArrears => !owes_rent,
    })
}

/// [`task_conditions_hold`] für die Ausführung (Untertasks), Bedürfnisse jetzt,
/// mit den Abbauraten des Agenten wie in der Schätzung (`AgentView::needs`).
pub(crate) fn task_conditions_hold_in_world(
    world: &World,
    entity: Entity,
    conditions: &[TaskCondition],
) -> bool {
    if conditions.is_empty() {
        return true;
    }
    let Some(needs) = world.get::<Needs>(entity) else {
        return false;
    };
    let now = world.resource::<Clock>().now;
    let needs = needs_at(needs, now, &agent_rates(world, entity), &NeedGains::new());
    task_conditions_hold(
        conditions,
        &needs,
        agent_role(world, entity),
        household_balance(world, entity),
        owes_rent(world, entity),
    )
}

/// Öffnung und Personal des Ladens (`AdmissionOpenOnArrival`,
/// `StaffOnDuty`, Issue #49, Entwurf 6.4) in der Schätzung: Der Besuch ist
/// die früheste erwartete Ankunft und das späteste erwartete Ende über alle
/// Orte der Einheit des Ladens; ohne Besuch gilt keine der beiden.
fn shop_conditions_hold(
    view: &AgentView,
    places: &PlaceIndex,
    world: &World,
    conditions: &[TaskCondition],
    bindings: &BTreeMap<String, Binding>,
    visits: &BTreeMap<PlaceId, (SimTime, SimTime)>,
) -> bool {
    shop_conditions_with(
        world,
        places,
        &view.access,
        view.id,
        conditions,
        bindings,
        |shop| visit_in_unit(places, visits, shop),
    )
}

/// [`shop_conditions_hold`] für die Ausführung (Untertasks): Besuch jetzt
/// (`visit = (now, now)`, Entwurf 6.4). Abbrüche wegen Schließung während
/// des Einkaufs bleiben #51.
pub(crate) fn shop_conditions_hold_in_world(
    world: &World,
    entity: Entity,
    conditions: &[TaskCondition],
    bindings: &BTreeMap<String, Binding>,
    access: &AccessContext,
) -> bool {
    if !conditions.iter().any(is_shop_condition) {
        return true;
    }
    let Some(agent) = world.get::<Agent>(entity) else {
        return false;
    };
    let now = world.resource::<Clock>().now;
    shop_conditions_with(
        world,
        world.resource::<PlaceIndex>(),
        access,
        agent.id,
        conditions,
        bindings,
        |_| Some((now, now)),
    )
}

fn is_shop_condition(condition: &TaskCondition) -> bool {
    matches!(
        condition,
        TaskCondition::AdmissionOpenOnArrival(_) | TaskCondition::StaffOnDuty(_)
    )
}

/// Gemeinsamer Kern von Schätzung und Ausführung; `visit` liefert den
/// Aufenthalt am Laden.
fn shop_conditions_with(
    world: &World,
    places: &PlaceIndex,
    access: &AccessContext,
    buyer: AgentId,
    conditions: &[TaskCondition],
    bindings: &BTreeMap<String, Binding>,
    visit: impl Fn(PlaceId) -> Option<(SimTime, SimTime)>,
) -> bool {
    conditions.iter().all(|condition| {
        let (shop, staff) = match condition {
            TaskCondition::AdmissionOpenOnArrival(shop) => (shop, false),
            TaskCondition::StaffOnDuty(shop) => (shop, true),
            TaskCondition::NeedBelow(..)
            | TaskCondition::HasRole(_)
            | TaskCondition::MoneyAtLeast(_)
            | TaskCondition::NoRentArrears => return true,
        };
        let Some(shop) = binding_name(shop)
            .and_then(|name| bindings.get(name))
            .and_then(|&b| binding_place(world, b))
        else {
            return false;
        };
        let Some(visit) = visit(shop) else {
            return false;
        };
        if staff {
            staff_on_duty(world, buyer, shop, visit)
        } else {
            admission_open(places, access, shop, visit)
        }
    })
}

/// Aufenthalt in der Einheit von `shop`: früheste Ankunft, spätestes Ende
/// über alle Orte der Einheit (`select_object` und `select_queue` wählen
/// ebenfalls über die Einheit).
fn visit_in_unit(
    places: &PlaceIndex,
    visits: &BTreeMap<PlaceId, (SimTime, SimTime)>,
    shop: PlaceId,
) -> Option<(SimTime, SimTime)> {
    places
        .places_in_unit(shop)
        .iter()
        .filter_map(|p| visits.get(p))
        .fold(None, |acc, &(arrival, end)| {
            Some(acc.map_or((arrival, end), |(a, e): (SimTime, SimTime)| {
                (a.min(arrival), e.max(end))
            }))
        })
}

/// Lässt `shop` Kundschaft bei Ankunft ein und hat bis zum Ende offen?
/// Kundensicht: Personalrechte zählen nicht (Bäcker um 04:30 kaufen nicht).
fn admission_open(
    places: &PlaceIndex,
    access: &AccessContext,
    shop: PlaceId,
    (arrival, end): (SimTime, SimTime),
) -> bool {
    // Ankunft vom Ort des Kontexts aus (von außen bis zum letzten Einlass,
    // drin bis Ladenschluss), Ende im Laden (bis Ladenschluss), beides als
    // neue Aktivität (Issue #51, Entwurf 1.3).
    customer_admits(places, access, shop, arrival, access.inside)
        && customer_admits(places, access, shop, end, Some(shop))
}

/// Kundensicht (Notiz 0030, Issue #65): Darf in `place` um `at` eine neue
/// Aktivität beginnen, ohne Personalrechte? `inside` ist der Ort, von dem
/// aus betreten wird: von außen bis zum letzten Einlass, aus derselben
/// Einheit bis Ladenschluss (Issue #51). Die übrigen Rechte (Haushalt,
/// Sperren, Kundenfenster) kommen aus `access`.
pub(crate) fn customer_admits(
    places: &PlaceIndex,
    access: &AccessContext,
    place: PlaceId,
    at: SimTime,
    inside: Option<PlaceId>,
) -> bool {
    places.can_enter(
        place,
        &AccessContext {
            time: Some(at),
            staff_places: BTreeSet::new(),
            inside,
            purpose: AccessPurpose::Activity,
            ..access.clone()
        },
    )
}

/// Ist bei Ankunft und am Ende jemand aus `BusinessStaff[shop]` außer
/// `buyer` im Dienst (harter Arbeitsblock, wie `CallSite::check`)? Die
/// Käuferin selbst zählt nicht: Wer ansteht, wird nicht gerufen.
fn staff_on_duty(
    world: &World,
    buyer: AgentId,
    shop: PlaceId,
    (arrival, end): (SimTime, SimTime),
) -> bool {
    let index = &world.resource::<AgentIndex>().0;
    let on_duty = |plans: &DayPlans, time: SimTime| {
        plans
            .block_at(time)
            .is_some_and(|b| b.kind == BlockKind::Work && b.hardness == BlockHardness::Hard)
    };
    world
        .resource::<crate::goods::BusinessStaff>()
        .at(shop)
        .filter(|&agent| agent != buyer)
        .any(|agent| {
            index
                .get(&agent)
                .and_then(|&e| world.get::<DayPlans>(e))
                .is_some_and(|plans| on_duty(plans, arrival) && on_duty(plans, end))
        })
}

/// Zugangskontext eines Agenten (ohne Zeit): Haushalt aus der Wohnung,
/// Personalrechte aus Arbeitsplatz und Rolle, dynamische Sperren,
/// Kundenfenster der Betriebe, der Ort, von dem aus er betritt (Issue #51),
/// die Mängel der eigenen Wohnung (Issue #52, Notunterkunft) und die Orte des
/// eigenen Auftrags (Issue #54, Entwurf 1.9: `job_places` gelten vor Sperren,
/// Kundenfenster und `HouseholdOnly`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn access_context(
    places: &PlaceIndex,
    locks: &PlaceLocks,
    customer: &CustomerHoursView,
    location: Option<PlaceId>,
    known: Option<&KnownPlaces>,
    role: Option<(&Role, &RoleDef)>,
    home_lacking: BTreeSet<String>,
    job_places: &[PlaceId],
) -> AccessContext {
    let mut ctx = AccessContext {
        locked_places: locks.0.clone(),
        customer_hours: customer.for_access(),
        inside: location,
        home_lacking,
        ..AccessContext::default()
    };
    if let Some(home) = known.and_then(|k| k.home) {
        match places.meta(home) {
            Some(m) => {
                ctx.household_units
                    .insert(m.unit_id.clone().unwrap_or_else(|| m.key.clone()));
            }
            None => {
                ctx.unlocked_places.insert(home);
            }
        }
    }
    if let Some((role, def)) = role {
        ctx.staff_places.extend(def.staff_access.iter().cloned());
        if let Some(meta) = role.workplace.and_then(|w| places.meta(w)) {
            ctx.staff_places.insert(meta.key.clone());
            if let Some(unit) = &meta.unit_id {
                ctx.staff_places.insert(unit.clone());
            }
        }
    }
    ctx.unlocked_places.extend(job_places.iter().copied());
    ctx
}

/// Kandidatenorte in der Reihenfolge der Stufen, ohne Duplikate.
fn candidate_places(places: &PlaceIndex, view: &AgentView) -> Vec<(PlaceId, CandidateTier)> {
    match view.location {
        Some(here) => candidate_places_from(places, here, view.known, view.role),
        None => Vec::new(),
    }
}

/// Kandidatenorte von `here` aus: aktueller Raum, Gebäude, bekannte Orte
/// (jeweils die ganze Einheit).
fn candidate_places_from(
    places: &PlaceIndex,
    here: PlaceId,
    known_places: Option<&KnownPlaces>,
    role: Option<(&Role, &RoleDef)>,
) -> Vec<(PlaceId, CandidateTier)> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut push = |p: PlaceId, tier: CandidateTier, out: &mut Vec<_>| {
        if seen.insert(p) {
            out.push((p, tier));
        }
    };
    push(here, CandidateTier::CurrentRoom, &mut out);
    for p in places.places_in_building(here) {
        push(p, CandidateTier::Building, &mut out);
    }
    let mut known = Vec::new();
    if let Some(k) = known_places {
        known.extend(k.home);
    }
    if let Some((role, _)) = role {
        known.extend(role.workplace);
    }
    if let Some(k) = known_places {
        known.extend(k.permanent.iter().copied());
        known.extend(k.recent.iter().rev());
    }
    for place in known {
        for &p in places.unit_of(&place) {
            push(p, CandidateTier::KnownPlace, &mut out);
        }
    }
    out
}

/// Bewertet alle Kandidaten eines Agenten. Rein lesend und unabhängig von
/// anderen Agenten. Liefert dazu, wann in der Morgenroutine das früheste
/// belegte Objekt frei wird ([`await_busy`]).
fn score_agent(
    view: &AgentView,
    places: &PlaceIndex,
    objects_by_place: &BTreeMap<PlaceId, Vec<(ObjectId, Entity)>>,
    world: &World,
) -> (Vec<CandidateScore>, Option<SimTime>) {
    let catalog = world.resource::<ObjectCatalog>();
    let curves = world.resource::<NeedCurves>();
    let rates = &*view.rates;
    let urgency = household::base_urgency(world);
    let rules = goods_rules(world);
    let mut out = Vec::new();
    let Some(here) = view.location else {
        return (out, None);
    };
    // Einmal je Bewertung; die zusammengesetzten Tasks lesen dieselbe Liste.
    let candidates = candidate_places(places, view);
    let kept = crate::player::job::kept_counter(world);
    let kept = kept.and_then(|(helper, till)| (helper != view.id).then_some(till));
    for &(place, tier) in &candidates {
        let Some(objects) = objects_by_place.get(&place) else {
            continue;
        };
        let Some(route_ticks) = view.routes(places).ticks(here, place) else {
            continue; // unerreichbar
        };
        let arrival = view.now + route_ticks;
        let room_accessible = admits_activity(view, places, place, arrival);
        if !room_accessible {
            continue; // z. B. bei Ankunft geschlossen
        }
        let is_staff = view.is_staff(places, place);
        let ctx = InteractionContext::npc(room_accessible, is_staff);
        // Weckzeit für Interaktionen mit Wecker an diesem Ort: vor der
        // Schicht (Notiz 0012) oder am Ende der Schlafenszeit (Notiz 0014).
        // Erst berechnet, wenn ein Objekt hier eine solche Interaktion anbietet.
        let mut alarm: Option<Option<SimTime>> = None;
        let mut alarm_here = || *alarm.get_or_insert_with(|| alarm_at(view, places, place));
        for &(object_id, object_entity) in objects {
            let (Some(object), Some(state)) = (
                world.get::<SmartObject>(object_entity),
                world.get::<ObjectState>(object_entity),
            ) else {
                continue;
            };
            let Some(object_def) = catalog.objects.get(&object.type_id) else {
                continue;
            };
            for interaction_id in &object_def.interactions {
                let Some(interaction) = catalog.interactions.get(interaction_id) else {
                    continue;
                };
                // Mehrpersonen-Interaktionen sind keine impliziten Kandidaten
                // (Issue #48): Sonst wartete z. B. Personal ohne Kundschaft an
                // der Theke. Erreichbar sind sie über `Interact` mit ihrer ID.
                if interaction.actors.len() > 1 {
                    continue;
                }
                // Keine impliziten Waren-Wechsel (Issue #49, Entwurf 3.4):
                // Unbezahlte Ware entsteht nur in Tasks mit `ReturnGoods`.
                if goods::moves_goods(interaction) {
                    continue;
                }
                // Reparaturen nur als Taskschritt (Issue #54, Entwurf 6.4):
                // `MayModify` verlangt einen Auftrag, und `craft.job` hält
                // Vorbereitung, Reparatur und Abschluss zusammen.
                if modifies_object(interaction) {
                    continue;
                }
                // Um eine Stelle geht es nur mit `job.seek` (Notiz 0065).
                if job::concerns(interaction) {
                    continue;
                }
                // Gelegenheitsjobs holt der Spieler nur mit seinen Tasks (Issue #170).
                if crate::player::gig::concerns(interaction)
                    || crate::player::lodging::concerns(interaction)
                {
                    continue;
                }
                // Nur für den Spieler von Hand, oder ohne Anlass: Beides steht ohne Weg,
                // Slot und Vertrag fest. Verzehr wirbt erst mit seiner Ware.
                let tags = &interaction.tags;
                if !interaction.modes.contains(&ExecutionMode::Npc)
                    || (!goods::has_goods_effects(interaction)
                        && !view.is_duty(tags)
                        && lacks_occasion(view, curves, tags, &interaction.advertises, urgency))
                {
                    continue;
                }
                // In die Werkstatt fährt in der Freizeit niemand zum Essen
                // (Notiz 0077).
                if place != here
                    && !view.in_hard_work_block()
                    && crate::craft::is_workshop_meal(world, place, tags)
                {
                    continue;
                }
                // Weckreiz (Notiz 0016): Wer ein Bedürfnis schon fast
                // ausgeschöpft hat, wird bald wieder geweckt.
                let need_wake = need_wake_time(
                    &interaction.wake_below,
                    interaction,
                    &view.needs,
                    rates,
                    view.now,
                );
                let alarm = if interaction.ends_before_work {
                    alarm_here()
                } else {
                    None
                };
                let alarm = alarm.into_iter().chain(need_wake).min();
                // Bei Ankunft nach der Weckzeit gäbe es nur einen Schlaf von
                // einem Tick, immer wieder bis Schichtbeginn: nicht anbieten.
                if alarm.is_some_and(|alarm| view.now + route_ticks >= alarm) {
                    continue;
                }
                // Was über den Aufbruch zur nächsten Schicht hinaus laufen
                // könnte, wird nicht angeboten (Notiz 0013). Ausgenommen sind
                // Pflichten und Interaktionen mit Wecker.
                if !interaction.ends_before_work
                    && !view.is_duty(&interaction.tags)
                    && view.must_leave_before(
                        view.now + route_ticks + interaction.duration.max_ticks(),
                    )
                {
                    continue;
                }
                let end = view.now + route_ticks + interaction.duration.max_ticks();
                if view.misses_moving_out(places, place, end) {
                    continue;
                }
                let Some(slot) = actor_slot(object_def, interaction, ActorSide::Auto { is_staff })
                else {
                    continue;
                };
                if kept == Some(object_id) && slot.binding == SlotBinding::Staff {
                    continue;
                }
                // Kunden-Slots gelten für Personal nur zur Kundenzeit
                // (Issue #65, Notiz 0030): Kundensicht bei Ankunft.
                let ctx = InteractionContext {
                    customer_admitted: !is_staff
                        || slot.binding != SlotBinding::Customer
                        || customer_admits(
                            places,
                            &view.access,
                            place,
                            arrival,
                            view.access.inside,
                        ),
                    ..ctx
                };
                let Some(goods_view) = ObjectInWorld::of(world, object_entity, interaction) else {
                    continue;
                };
                let actor = view.goods(view.money);
                // Fehlt nur der freie Slot, lohnt vielleicht das Warten
                // (`await_busy`).
                let free_at = match slot_free_for(world, view.id, object_id, state, &slot.id) {
                    Ok(()) => None,
                    Err(Some(free_at)) => Some(free_at),
                    Err(None) => continue,
                };
                if check_contract(
                    interaction,
                    state,
                    &slot.id,
                    slot.binding,
                    ctx,
                    &actor,
                    &goods_view.view(),
                    rules,
                    false,
                )
                .is_err()
                {
                    continue; // Vertrag nicht erfüllt
                }
                // Verzehr (`ConsumeTag`) wirbt mit dem Gewinn der Ware, die er
                // äße (Entwurf 3.4); Bewertung und Anlass lesen dieselbe
                // Werbung. Ohne passende Ware scheitert schon der Vertrag.
                let advertises = if goods::has_goods_effects(interaction) {
                    let (catalog, ..) = rules;
                    match goods::plan_effects(interaction, &actor, &goods_view.view(), catalog) {
                        Ok(plan) => goods::advertised_with(interaction, &plan),
                        Err(_) => continue,
                    }
                } else {
                    Cow::Borrowed(&interaction.advertises)
                };
                let scored = score_task(
                    view,
                    curves,
                    &advertises,
                    &interaction.tags,
                    view.is_duty(&interaction.tags),
                    false,
                    alarm,
                    urgency,
                    CandidateScore {
                        object_id,
                        object_entity,
                        interaction_id: interaction.id.clone(),
                        slot: slot.id.clone(),
                        item: None,
                        place,
                        tier,
                        route_ticks,
                        is_staff,
                        need_terms: Vec::new(),
                        duty: 0.0,
                        route_cost: 0.0,
                        money_cost: money_cost(
                            interaction_price(&interaction.effects),
                            view.money,
                            view.personality.thrift,
                            view.decision,
                        ),
                        plan_penalty: 0.0,
                        plan_bonus: 0.0,
                        preference: away_bath(view, places, world, place, interaction),
                        total: 0.0,
                        task_id: interaction.id.clone(),
                        bindings: BTreeMap::from([(
                            OBJECT_BINDING.to_owned(),
                            Binding::Object(object_id),
                        )]),
                        claim_route_ticks: Some(route_ticks),
                        last_arrival: view.now + route_ticks,
                        duration_ticks: route_ticks + expected_ticks(interaction),
                        abort_penalty: view.abort_penalty(&interaction.id),
                        event_bonus: 0.0,
                        event: None,
                        free_at,
                        status_bonus: 0.0,
                    },
                );
                // Nicht endliche Scores würden `total_cmp` nach vorn sortieren.
                if scored.total.is_finite() && has_occasion(view.decision, &scored, &advertises) {
                    out.push(scored);
                }
            }
        }
    }
    items::score_loose_items(view, places, world, curves, &candidates, &mut out);
    score_defined_tasks(view, places, world, curves, &candidates, &mut out);
    let slot_free_at = await_busy(view, &mut out);
    sort_candidates(&mut out);
    (out, slot_free_at)
}

/// Abzug für das Bad außer Haus (`decision.away_bath_points`, Notiz 0107): Wer in seiner Wohnung
/// dasselbe tun kann, tut es lieber dort. Ohne Wohnung oder ohne eigene Dusche fällt er weg.
fn away_bath(
    view: &AgentView,
    places: &PlaceIndex,
    world: &World,
    place: PlaceId,
    interaction: &Interaction,
) -> f32 {
    if view.housed != Some(true) || !interaction.tags.iter().any(|t| t == OWN_BATH_TAG) {
        return 0.0;
    }
    let Some(home) = view.known.and_then(|k| k.home) else {
        return 0.0;
    };
    let unit = places.unit_of(&home);
    let offers = |&(_, object): &(ObjectId, Entity)| {
        let object = world.get::<SmartObject>(object);
        let catalog = world.resource::<ObjectCatalog>();
        object
            .and_then(|o| catalog.objects.get(&o.type_id))
            .is_some_and(|t| t.interactions.contains(&interaction.id))
    };
    let here = world.resource::<ObjectsByPlace>();
    let mut own = unit.iter().filter_map(|room| here.0.get(room)).flatten();
    if !unit.contains(&place) && own.any(offers) {
        -view.decision.away_bath_points
    } else {
        0.0
    }
}

/// Darf der Agent an `place` bei Ankunft `arrival` Neues beginnen (Issue #51)?
/// Von außen bis zum letzten Einlass, drin bis Ladenschluss. An Orten des
/// eigenen Auftrags ohne dessen Freigabe (Issue #54, Entwurf 1.9): Sie gilt
/// für Weg und Auftrag, nicht für Aktivitäten (Sofa, TV, Bett der Nachbarn).
fn admits_activity(
    view: &AgentView,
    places: &PlaceIndex,
    place: PlaceId,
    arrival: SimTime,
) -> bool {
    let access = match &view.access_without_job {
        Some(without) if view.job_places.binary_search(&place).is_ok() => without,
        _ => &view.access,
    };
    let entry = Entry {
        time: Some(arrival),
        inside: access.inside,
        purpose: AccessPurpose::Activity,
    };
    places.can_enter_as(place, access, entry)
}

/// Nimmt die belegten Kandidaten ([`CandidateScore::free_at`]) aus der Wahl,
/// mit zwei Ausnahmen für die Bedürfnisse aus [`PRE_SHIFT_NEEDS`] (nicht für
/// Bett, Sofa oder Pflichten):
///
/// - Der Agent könnte zum selben Zweck woandershin gehen, wäre aber nicht
///   später am Ziel, wenn er erst hier wartet, bis der Slot frei ist: Dann
///   ersetzt der belegte Kandidat die entfernten (Issue #190, Notiz 0028).
///   Bei einer Reservierung zählt dafür die Ankunft des anderen; danach sieht
///   der Agent neu nach und vergleicht mit dem dann bekannten Ende.
///   Niemand fährt 27 Minuten zur Toilette der Werkstatt, weil die eigene noch
///   zwei Minuten belegt ist.
/// - In der Morgenroutine weckt das früheste solche Objekt im selben Haus
///   Untätige (Notiz 0022). Diese Zeit kommt zurück.
fn await_busy(view: &AgentView, out: &mut Vec<CandidateScore>) -> Option<SimTime> {
    let (mut busy, free): (Vec<_>, Vec<_>) = out.drain(..).partition(|c| c.free_at.is_some());
    *out = free;
    busy.retain(|b| b.total > 0.0 && serves_pre_shift_need(b));
    let slot_free_at = busy
        .iter()
        .filter(|b| view.in_morning_routine() && b.tier != CandidateTier::KnownPlace)
        .filter_map(|b| b.free_at)
        .min();
    busy.retain(|b| {
        out.iter()
            .filter(|c| c.task_id == b.task_id && c.total > 0.0)
            .map(|c| c.last_arrival)
            .min()
            .zip(b.free_at)
            .is_some_and(|(there, free)| free + b.route_ticks <= there)
    });
    out.retain(|c| !busy.iter().any(|b| b.task_id == c.task_id));
    out.append(&mut busy);
    slot_free_at
}

/// Absteigend nach Score; Gleichstand nach stabiler ID (stabil sortiert).
fn sort_candidates(out: &mut [CandidateScore]) {
    out.sort_by(|a, b| {
        b.total
            .total_cmp(&a.total)
            .then(a.object_id.cmp(&b.object_id))
            .then_with(|| a.interaction_id.cmp(&b.interaction_id))
            .then(a.item.cmp(&b.item))
            .then_with(|| a.task_id.cmp(&b.task_id))
    });
}

/// Ereignis-Kandidat (Entwurf #48, Abschnitt 4.3): die gerufene Interaktion
/// genau am gerufenen Objekt, am Staff-Slot (`ActorSide::Staff`). Gültig nur,
/// wenn der Ruf noch an diesen Agenten geht und er ihn annehmen kann
/// ([`can_take_call`], dasselbe Prädikat wie die Empfängerwahl), ein Weg
/// besteht und der Slot frei ist. Bewertet wie ein Task (Werbung der
/// Interaktion) plus `event_points_per_priority` je Prioritätspunkt, ohne
/// Abbruch-Malus (Wiederholungen begrenzt `declined`). Konkurriert normal um
/// den Staff-Slot. `None` heißt: ablehnen.
fn event_candidate(
    view: &AgentView,
    entity: Entity,
    places: &PlaceIndex,
    world: &World,
    event: &SimEvent,
) -> Option<CandidateScore> {
    let key = event.key();
    let call = world.resource::<Calls>().get(&key)?;
    if call.recipient != Some(view.id) {
        return None;
    }
    can_take_call(world, view.id, entity, &key, call)?;
    let (target, place) = target_at_object(
        world,
        event.object,
        InteractionMatch::Id(&event.interaction),
        ActorSide::Staff,
    )?;
    let here = view.location?;
    let route = view.routes(places).ticks(here, place)?;
    let is_staff = view.is_staff(places, place);
    if target.slot != call.slot
        || !target_startable(world, &target, is_staff, &view.goods(view.money))
    {
        return None;
    }
    let interaction = world
        .resource::<ObjectCatalog>()
        .interactions
        .get(&event.interaction)?;
    let tier = candidate_places(places, view)
        .into_iter()
        .find(|&(p, _)| p == place)
        .map_or(CandidateTier::KnownPlace, |(_, t)| t);
    let scored = score_task(
        view,
        world.resource::<NeedCurves>(),
        &interaction.advertises,
        &interaction.tags,
        view.is_duty(&interaction.tags),
        false,
        None,
        household::base_urgency(world),
        CandidateScore {
            object_id: target.object_id,
            object_entity: target.object_entity,
            interaction_id: target.interaction_id.clone(),
            slot: target.slot.clone(),
            item: target.item,
            place,
            tier,
            route_ticks: route,
            is_staff,
            need_terms: Vec::new(),
            duty: 0.0,
            route_cost: 0.0,
            money_cost: 0.0,
            plan_penalty: 0.0,
            plan_bonus: 0.0,
            preference: 0.0,
            total: 0.0,
            task_id: interaction.id.clone(),
            bindings: BTreeMap::from([(
                OBJECT_BINDING.to_owned(),
                Binding::Object(target.object_id),
            )]),
            claim_route_ticks: Some(route),
            last_arrival: view.now + route,
            duration_ticks: route + expected_ticks(interaction),
            abort_penalty: 0.0,
            event_bonus: view.decision.event_points_per_priority * f32::from(event.priority),
            event: Some(key),
            free_at: None,
            status_bonus: 0.0,
        },
    );
    scored.total.is_finite().then_some(scored)
}

/// Weckzeit für Interaktionen mit Wecker an `place`: vor der Schicht
/// (Notiz 0012) oder am Ende der Schlafenszeit (Notiz 0014).
fn alarm_at(view: &AgentView, places: &PlaceIndex, place: PlaceId) -> Option<SimTime> {
    let before_work = view.next_shift.and_then(|shift| {
        let work = view.role.and_then(|(r, _)| r.workplace)?;
        let route = view.routes(places).ticks(place, work)?;
        Some(SimTime::from_ticks(
            shift.ticks().saturating_sub(route + WAKE_BUFFER_TICKS),
        ))
    });
    [before_work, view.bedtime_end].into_iter().flatten().min()
}

/// Stand der Schätzung eines zusammengesetzten Tasks.
#[derive(Clone, Debug)]
struct TaskEstimate {
    /// Summe der Wege.
    route_ticks: u64,
    /// Ziel und Ort des ersten `Interact`-Schritts.
    first: Option<(StepTarget, PlaceId)>,
    /// Weg zum ersten Ziel, wenn der erste Schritt ein `Interact` auf oberster
    /// Ebene ist (siehe [`CandidateScore::claim_route_ticks`]).
    claim_route_ticks: Option<u64>,
    /// Ein ausführbarer Schritt wurde schon geschätzt.
    leaf_seen: bool,
    last_arrival: SimTime,
    /// Geschätzter Ort nach dem bisher geschätzten Schritt.
    pos: PlaceId,
    /// Erwartete Uhr (erwartete Dauern).
    clock: SimTime,
    /// Ungünstigste Uhr (längste Dauern, volle Zeitlimits).
    worst: SimTime,
    /// Summe der Preise der bisher geschätzten `Interact`-Schritte
    /// (`economy::interaction_price` plus Warenpreis aus `plan_effects`,
    /// Entwurf 6.2): Geldkosten-Term des Tasks und erwarteter Kassenstand
    /// für `MoneyAtLeast` und `MoneyCoversGoods` späterer Schritte.
    price: Money,
    /// Ungeduldsgrenze beim Einreihen (`queues::patience_ticks`): Werbung
    /// des obersten Tasks, Bedürfnisse zum Bewertungszeitpunkt.
    patience: u64,
    /// Objekte, zu denen ein `Queue`-Schritt führt: Ein `Interact` auf ihnen
    /// prüft nur den Vertrag (`tasks::target_admissible`), denn eine besetzte
    /// Theke ist hinter einer Schlange der Normalfall (Entwurf #48).
    queued_objects: BTreeSet<ObjectId>,
    /// Erwartete Tasche nach den bisher geschätzten Schritten (Issue #49,
    /// Entwurf 6.1). Start: die echte Tasche ([`AgentView::carried`]).
    held: Vec<HeldGoods>,
    /// Erste erwartete Ankunft und letztes erwartetes Ende je Ort, an dem ein
    /// `Interact` oder `Queue` geschätzt wurde (`AdmissionOpenOnArrival`,
    /// `StaffOnDuty`; gelesen über die Einheit des Ladens, Entwurf 6.4).
    visits: BTreeMap<PlaceId, (SimTime, SimTime)>,
    /// Objekt und erwartetes Ende der Reparatur nach einem `Order`-Schritt
    /// (Issue #54, Entwurf 7.1): Ein folgender `Wait` auf
    /// `ObjectFlag(obj, "broken", false)` endet dann dort statt nach dem
    /// vollen Zeitlimit.
    order_ready: Option<(ObjectId, SimTime)>,
    /// Einem Schritt fehlt nur der freie Slot; der späteste neue Blick aller
    /// Schritte ([`CandidateScore::free_at`]).
    free_at: Option<SimTime>,
}

impl TaskEstimate {
    /// Warensicht des Akteurs zum Stand der Schätzung: Kassenstand minus die
    /// bisher erwarteten Preise, erwartete Tasche (Entwurf 6.1).
    fn actor<'a>(&'a self, view: &'a AgentView) -> ActorGoods<'a> {
        ActorGoods {
            agent: view.id,
            household: view.household.as_ref(),
            balance: view.money.map(|m| m - self.price),
            held: &self.held,
            capacity: view.capacity,
            members: view.members,
            pantry_need: view.pantry_need,
            food_bank_need: view.food_bank_need,
            housed: view.housed,
            rights: view.rights,
            statuses: &view.statuses,
        }
    }

    /// Trägt einen Aufenthalt an `place` von `arrival` bis `end` ein.
    fn visit(&mut self, place: PlaceId, arrival: SimTime, end: SimTime) {
        self.visits
            .entry(place)
            .and_modify(|v| *v = (v.0.min(arrival), v.1.max(end)))
            .or_insert((arrival, end));
    }
}

/// Bewertet die zusammengesetzten Tasks aus `tasks.ron` (Notiz 0021). Tasks
/// mit `inputs` sind nur als `SubTask` nutzbar und keine Kandidaten.
fn score_defined_tasks(
    view: &AgentView,
    places: &PlaceIndex,
    world: &World,
    curves: &NeedCurves,
    candidates: &[(PlaceId, CandidateTier)],
    out: &mut Vec<CandidateScore>,
) {
    let catalog = world.resource::<TaskCatalog>();
    if catalog.tasks.values().all(|t| !t.def.inputs.is_empty()) {
        return;
    }
    let Some(here) = view.location else {
        return;
    };
    let foraging = forage::due(view, places, world, candidates, here);
    let autopilot = crate::player::is_on_autopilot(world, view.id);
    for spec in catalog.tasks.values() {
        // Vom Sammeln des Spielers höchstens ein Schritt, und der ersetzt den eigenen Gang
        // mit Leergut (Notiz 0081).
        let id = spec.def.id.as_str();
        if forage::is_task(id) && foraging != Some(id)
            || id == RETURN_EMPTIES_TASK && foraging.is_some()
            // Ausgehen ist die Sache des Spielers: Der Autopilot gäbe sonst aus, was für Miete und
            // Raten gedacht ist (Notiz 0107).
            || autopilot && spec.def.residents_only
        {
            continue;
        }
        if let Some(c) = score_defined_task(view, places, world, curves, spec, here, candidates)
            && !gig::too_late(world, view.id, id, view.now + c.duration_ticks)
        {
            out.push(c);
        }
    }
}

/// Schätzt und bewertet einen zusammengesetzten Task. Kandidat nur, wenn alle
/// Ziele erreichbar und bei der geschätzten Ankunft zugänglich sind, die
/// Interaktionsverträge gelten und der Task nicht über den Aufbruch zur
/// Schicht hinaus laufen könnte (außer Pflichten). Fehlt dazu nur ein freier
/// Slot, trägt er [`CandidateScore::free_at`].
fn score_defined_task(
    view: &AgentView,
    places: &PlaceIndex,
    world: &World,
    curves: &NeedCurves,
    spec: &TaskSpec,
    here: PlaceId,
    candidates: &[(PlaceId, CandidateTier)],
) -> Option<CandidateScore> {
    let def = &spec.def;
    if !def.inputs.is_empty() {
        return None;
    }
    // Billige Vorprüfungen vor der Schätzung (Issue #52, Entwurf 5.12), die
    // Rolle zuerst.
    if !task_conditions_hold(
        &def.conditions,
        &view.needs,
        view.role,
        view.money,
        view.owes_rent,
    ) {
        return None;
    }
    let household_urgency = household_precheck(view, world, def)?;
    let is_duty = view.is_duty(&def.allowed_in);
    let (tags, advertises) = (&def.allowed_in, &def.advertises);
    if !is_duty && lacks_occasion(view, curves, tags, advertises, household_urgency) {
        return None;
    }
    let mut bindings = BTreeMap::new();
    for (name, source) in &def.bind_at_start {
        // Wie `resolve_binding_source`, aber mit den Kandidatenorten der
        // Bewertung (`here` ist der Standort der Sicht).
        let nearest =
            |kind: &str| best_place_of_type(&view.routes(places), candidates, kind, here, view.now);
        let value = match source {
            BindingSource::Home => view.known.and_then(|k| k.home).map(Binding::Place),
            BindingSource::BestPlaceOfType(kind) => nearest(kind),
            BindingSource::AssignedJob => view.job.map(|j| Binding::Object(j.object)),
            BindingSource::FrontOf(kind) => front_of(places, nearest(kind)?),
            BindingSource::CarriedGoods(_) | BindingSource::StoredGoods(_) => {
                own_goods(world, &view.goods(view.money), view.known, source)
            }
            BindingSource::LeastRecentlyVisitedPlace(tag) => {
                let routes = view.routes(places);
                let any = |_| true;
                least_recently_visited(world, &routes, view.visited, tag, here, view.now, any)
            }
            BindingSource::DrinkingSpot(tag) => {
                let routes = view.routes(places);
                drinking_spot(world, &routes, view.visited, tag, here, view.now)
            }
        }?;
        bindings.insert(name.clone(), value);
    }
    let start_bindings = bindings.clone();
    let mut est = TaskEstimate {
        route_ticks: 0,
        first: None,
        claim_route_ticks: None,
        leaf_seen: false,
        last_arrival: view.now,
        pos: here,
        clock: view.now,
        worst: view.now,
        price: Money::ZERO,
        patience: patience_ticks(
            &view.personality,
            &view.needs,
            &def.advertises,
            curves,
            world.resource::<QueueRules>(),
        ),
        queued_objects: BTreeSet::new(),
        held: view.carried.clone(),
        visits: BTreeMap::new(),
        order_ready: None,
        free_at: None,
    };
    estimate_steps(
        view,
        places,
        world,
        &def.steps,
        &mut bindings,
        &mut est,
        true,
        0,
    )?;
    if !shop_conditions_hold(view, places, world, &def.conditions, &bindings, &est.visits) {
        return None;
    }
    // Ohne Wohnung spart er für eine neue (Notiz 0070): Solange er noch eine Portion von der
    // Tafel hat, kauft er nichts.
    if est.price.is_positive() && view.housed == Some(false) {
        let catalog = world.resource::<goods::GoodsCatalog>();
        let meal = |h: &goods::HeldGoods| catalog.has_tag(&h.good, household::READY_MEAL_TAG);
        if view.carried.iter().any(meal) {
            return None;
        }
    }
    let (target, place) = est.first.clone()?;
    if def.id == job::SEEK_TASK && !job::seeks_at(world, view.id, place) {
        return None;
    }
    let duration_ticks = est.clock - view.now;
    if spec.max_ticks.is_some_and(|max| duration_ticks > max) {
        return None; // liefe sicher in das Zeitlimit
    }
    if !is_duty && view.must_leave_before(est.worst) {
        return None;
    }
    // Führt etwas davon aus der Wohnung, muss alles zusammen vor dem Auszug fertig sein.
    let mut stops = est.visits.keys().chain([&place, &est.pos]);
    if stops.any(|&stop| view.misses_moving_out(places, stop, est.worst)) {
        return None;
    }
    let money = money_cost(
        est.price,
        view.money,
        view.personality.thrift,
        view.decision,
    );
    let scored = score_task(
        view,
        curves,
        &def.advertises,
        &def.allowed_in,
        is_duty,
        view.has_own_role_condition(&def.conditions),
        None,
        household_urgency,
        CandidateScore {
            object_id: target.object_id,
            object_entity: target.object_entity,
            interaction_id: target.interaction_id,
            slot: target.slot,
            item: target.item,
            place,
            tier: candidates
                .iter()
                .find(|&&(p, _)| p == place)
                .map_or(CandidateTier::KnownPlace, |&(_, t)| t),
            route_ticks: est.route_ticks,
            is_staff: view.is_staff(places, place),
            need_terms: Vec::new(),
            duty: 0.0,
            route_cost: 0.0,
            money_cost: if def.household.is_some() {
                money.min(view.decision.household_money_cost_cap)
            } else {
                money
            },
            plan_penalty: 0.0,
            plan_bonus: 0.0,
            preference: 0.0,
            total: 0.0,
            task_id: def.id.clone(),
            bindings: start_bindings,
            claim_route_ticks: est.claim_route_ticks,
            last_arrival: est.last_arrival,
            duration_ticks,
            abort_penalty: view.abort_penalty(&def.id),
            event_bonus: 0.0,
            event: None,
            free_at: est.free_at,
            status_bonus: 0.0,
        },
    );
    (scored.total.is_finite() && has_occasion(view.decision, &scored, &def.advertises))
        .then_some(scored)
}

/// Vorprüfungen eines zusammengesetzten Tasks vor der Schätzung (Issue #52,
/// Entwurf 5.12), in dieser Reihenfolge: Haushaltsaufgabe nur für wen
/// `may_take` gilt; Kochen nur mit Vorrat oder getragener Zutat; Einräumen
/// nur mit getragener eigener Vorratsware; ein eigener Gang mit Leergut erst ab
/// `return_empties_from`, der des Flaschensammlers nach [`collector_return_due`]
/// (Issue #79); Arbeit sucht nur der Spieler im Autopilot (Notiz 0065).
/// `None`: kein Kandidat; sonst die Dringlichkeit des Terms „household“.
fn household_precheck(view: &AgentView, world: &World, def: &city_content::TaskDef) -> Option<f32> {
    if let Some(kind) = def.household {
        let hh = view.household_id?;
        let chores = world.resource::<HouseholdChores>();
        let balance = &world.resource::<ChoreRules>().balance;
        if !chores.may_take(balance, hh, kind, view.id, view.now) {
            return None;
        }
        return Some(chores.urgency(balance, hh, view.now).unwrap_or(1.0));
    }
    let carries = |tag: &str, own: bool| {
        let catalog = world.resource::<goods::GoodsCatalog>();
        view.carried
            .iter()
            .any(|h| (!own || h.is_own(view.household.as_ref())) && catalog.has_tag(&h.good, tag))
    };
    let empties =
        || choice::empties_volume(world.resource(), &view.carried, view.household.as_ref());
    // Gelegenheitsjobs (Issue #170): nur, was der Spieler gerade darf, dann aber dringend.
    if let Some(step) = gig::first_step(&def.id) {
        return view.rights.gigs.allows(step).then_some(1.0);
    }
    match def.id.as_str() {
        household::FOOD_COOK_TASK if view.pantry_stock == 0 && !carries(INGREDIENT_TAG, false) => {
            None
        }
        household::PANTRY_PUT_AWAY_TASK if !carries(PANTRY_TAG, true) => None,
        RETURN_EMPTIES_TASK if empties() < world.resource::<ItemRules>().0.return_empties_from => {
            None
        }
        RETURN_ALL_TASK if !collector_return_due(view, world, empties()) => None,
        // Ohne Wohnung (Notiz 0070): essen und wieder eine mieten, beides dringend.
        household::FETCH_MEALS_TASK => household::wants_meals(world, view.id).then_some(1.0),
        lodging::MOVE_IN_TASK => lodging::can_rent(world, view.id).then_some(1.0),
        // Was von beidem ansteht, hat `forage::due` schon entschieden.
        id if forage::is_task(id) => Some(1.0),
        // Ohne Stelle gibt es bald kein Geld: volle Dringlichkeit.
        job::SEEK_TASK => job::seeks_work(world, view.id).then_some(1.0),
        _ => Some(household::base_urgency(world)),
    }
}

/// Bringt der Flaschensammler sein Leergut jetzt weg? Ab
/// `collector_return_from`, in den letzten `collector_last_call_minutes` der
/// Schicht schon ab dem ersten Stück.
fn collector_return_due(view: &AgentView, world: &World, empties: u32) -> bool {
    let rules = &world.resource::<ItemRules>().0;
    let last_call = view.block.is_some_and(|(block, start)| {
        let minutes = u64::from(block.end_minute - block.start_minute);
        let end = start + minutes * SimTime::TICKS_PER_MINUTE;
        let lead = u64::from(rules.collector_last_call_minutes) * SimTime::TICKS_PER_MINUTE;
        block.kind == BlockKind::Work
            && block.hardness == BlockHardness::Hard
            && view.now + lead >= end
    });
    empties >= rules.collector_return_from || (last_call && empties > 0)
}

/// Wiedervorlage des untätigen Flaschensammlers (Issue #79): Hat er in der
/// Schicht eigenes Leergut, wartet er höchstens `collector_idle_recheck_minutes`
/// (in Ticks). Sonst verschliefe er mit voller Tasche das Öffnen des Ladens.
fn collector_idle_recheck_ticks(world: &World, entity: Entity, now: SimTime) -> Option<u64> {
    let (_, def) = agent_role(world, entity)?;
    if !def.duty_tags.iter().any(|t| t == RETURN_ALL_TASK) {
        return None;
    }
    let block = world.get::<DayPlans>(entity)?.block_at(now)?;
    if block.kind != BlockKind::Work || block.hardness != BlockHardness::Hard {
        return None;
    }
    let actor = goods::ActorInWorld::of(world, entity, &[])?;
    let actor = actor.view();
    (choice::empties_volume(world.resource(), actor.held, actor.household) > 0).then(|| {
        let rules = &world.resource::<ItemRules>().0;
        u64::from(rules.collector_idle_recheck_minutes) * SimTime::TICKS_PER_MINUTE
    })
}

#[allow(clippy::too_many_arguments)]
fn estimate_steps(
    view: &AgentView,
    places: &PlaceIndex,
    world: &World,
    steps: &[StepDef],
    bindings: &mut BTreeMap<String, Binding>,
    est: &mut TaskEstimate,
    top_level: bool,
    depth: u8,
) -> Option<()> {
    for (i, step) in steps.iter().enumerate() {
        estimate_step(
            view,
            places,
            world,
            step,
            bindings,
            est,
            top_level && i == 0,
            depth,
        )?;
    }
    Some(())
}

/// Schätzt einen Schritt mit denselben Funktionen wie die Ausführung
/// (`PlaceIndex::route`, `tasks::select_object`), damit die geschätzte
/// Ankunft der echten entspricht. `claimable`: erster Schritt auf oberster
/// Ebene.
#[allow(clippy::too_many_arguments)]
fn estimate_step(
    view: &AgentView,
    places: &PlaceIndex,
    world: &World,
    step: &StepDef,
    bindings: &mut BTreeMap<String, Binding>,
    est: &mut TaskEstimate,
    claimable: bool,
    depth: u8,
) -> Option<()> {
    let lookup = |bindings: &BTreeMap<String, Binding>, reference: &str| {
        bindings.get(binding_name(reference)?).copied()
    };
    match step {
        StepDef::Interact {
            id,
            tag,
            at,
            item,
            bind,
            ..
        } => {
            let matcher = InteractionMatch::of(id, tag)?;
            // An einem Gegenstand (Issue #79), aufgelöst wie in der
            // Ausführung (`execution::resolve_target`).
            let bound = lookup(bindings, at)?;
            let at_item = match item {
                Some(item) => match lookup(bindings, item)? {
                    Binding::Item(item) => Some((item, Some(bound))),
                    Binding::Object(_) | Binding::Place(_) => return None,
                },
                None => match bound {
                    Binding::Item(item) => Some((item, None)),
                    Binding::Object(_) | Binding::Place(_) => None,
                },
            };
            if let Some((item, into)) = at_item {
                let left = items::estimate_item_step(
                    view, places, world, matcher, item, into, est, claimable,
                )?;
                if let (Some(name), Some(left)) = (bind, left) {
                    bindings.insert(name.clone(), Binding::Item(left));
                }
                return Some(());
            }
            // Erwarteter Kassenstand und erwartete Tasche beim Start dieses
            // Schritts: Preise und Ware früherer Schritte bucht deren
            // Abschluss (Notiz 0019, Entwurf 6.1).
            let (target, place, route) = match bound {
                Binding::Object(object) => {
                    let staff =
                        view.is_staff(places, binding_place(world, Binding::Object(object))?);
                    // Hinter einer Schlange: Kundenseite, nur der Vertrag
                    // (bewusste Asymmetrie, Entwurf #48 Abschnitt 3; die
                    // Ausführung bekommt über `service_ready` einen freien
                    // Slot).
                    let queued = est.queued_objects.contains(&object);
                    let side = if queued {
                        ActorSide::Customer
                    } else {
                        ActorSide::Auto { is_staff: staff }
                    };
                    let (target, place) = target_at_object(world, object, matcher, side)?;
                    let route = view
                        .routes(places)
                        .ticks_on_arrival(est.pos, place, est.clock)?;
                    let actor = est.actor(view);
                    let ok = if queued {
                        target_admissible(world, &target, staff, &actor)
                    } else {
                        target_startable(world, &target, staff, &actor)
                    };
                    if !ok {
                        return None;
                    }
                    (target, place, route)
                }
                Binding::Item(_) => return None,
                Binding::Place(at) => {
                    let staff = |p: PlaceId| view.is_staff(places, p);
                    let selected = select_object(
                        world,
                        view.id,
                        est.pos,
                        est.clock,
                        at,
                        matcher,
                        &view.routes(places),
                        &staff,
                        &est.actor(view),
                    )?;
                    est.free_at = est.free_at.max(selected.free_at);
                    (selected.target, selected.place, selected.route_ticks)
                }
            };
            let interaction = world
                .resource::<ObjectCatalog>()
                .interactions
                .get(&target.interaction_id)?;
            // Bei mehreren Akteuren zahlt nur der Slot des ersten (Issue #48);
            // nur er nimmt, bezahlt und isst Ware.
            let pays = pays_once(interaction, &target.slot);
            // Derselbe Plan wie im Abschluss, gegen die erwartete Tasche.
            let plan = if pays && goods::has_goods_effects(interaction) {
                let object = ObjectInWorld::of(world, target.object_entity, interaction)?;
                let (catalog, ..) = goods_rules(world);
                let plan =
                    goods::plan_effects(interaction, &est.actor(view), &object.view(), catalog)
                        .ok()?;
                // Herstellung bei vollem Bestand ist kein Schritt (Issue #51).
                goods::production_blocked(interaction, &object.view(), &plan).ok()?;
                Some(plan)
            } else {
                None
            };
            let extra = plan
                .as_ref()
                .map_or(0, |plan| goods::extra_ticks(interaction, plan));
            advance_estimate(
                view,
                places,
                est,
                interaction,
                place,
                route,
                extra,
                claimable,
            )?;
            if pays {
                est.price += interaction_price(&interaction.effects);
            }
            // Ein genommener Posten wird gebunden; seine ID entsteht erst im
            // Abschluss (Entwurf 6.1).
            let mut bound = Binding::Object(target.object_id);
            if let Some(plan) = plan {
                est.price += plan.price;
                if plan.bind_change.is_some() {
                    bound = Binding::Item(ItemId::ESTIMATED);
                }
                est.held = plan.held_after;
            }
            if let Some(name) = bind {
                bindings.insert(name.clone(), bound);
            }
            if est.first.is_none() {
                est.first = Some((target, place));
            }
        }
        StepDef::GoTo(target) => {
            let place = binding_place(world, lookup(bindings, target)?)?;
            let route = view
                .routes(places)
                .ticks_on_arrival(est.pos, place, est.clock)?;
            let arrival = est.clock + route;
            est.leaf_seen = true;
            est.route_ticks += route;
            est.last_arrival = arrival;
            est.clock = arrival;
            est.worst = est.worst + route;
            est.pos = place;
        }
        StepDef::Wait { until, timeout } => {
            est.leaf_seen = true;
            let limit = timeout.to_ticks();
            if !wait_condition_holds(world, bindings, until) {
                // Warten auf die Reparatur nach `Order` (Issue #54, Entwurf
                // 7.1): bis zur gemeldeten Fertigstellung, höchstens das
                // Zeitlimit.
                let WaitCondition::ObjectFlag(target, flag, value) = until;
                let repaired = match (est.order_ready, lookup(bindings, target)) {
                    (Some((ordered, ready)), Some(Binding::Object(object)))
                        if ordered == object && flag == "broken" && !*value =>
                    {
                        Some(ready)
                    }
                    _ => None,
                };
                est.clock = match repaired {
                    Some(ready) => est.clock.max(ready).min(est.clock + limit),
                    None => est.clock + limit,
                };
            }
            est.worst = est.worst + limit;
        }
        StepDef::FirstOf(alternatives)
        | StepDef::WeightedOf {
            steps: alternatives,
            ..
        } => {
            // Wie die Ausführung (`execution::applicable`): die erste
            // Alternative, die geht, mit Zugang bei Ankunft über
            // `route_ticks_on_arrival`. `WeightedOf` zieht erst dort. Strenger
            // als dort sind nur Wecker, Weckreiz, die späteren Schritte eines
            // Untertasks (Notiz 0021) und bei `Queue` die Geduld (Wartezeit
            // über der Geduld: kein Kandidat; die Ausführung reiht sich
            // trotzdem ein).
            let (last, others) = alternatives.split_last()?;
            for alt in others {
                let mut b = bindings.clone();
                let mut e = est.clone();
                // Auf eine belegte Alternative wird nicht gewartet; wird ein
                // früherer Schritt erst später frei, stört sie nicht.
                if estimate_step(view, places, world, alt, &mut b, &mut e, false, depth).is_some()
                    && e.free_at == est.free_at
                {
                    *bindings = b;
                    *est = e;
                    return Some(());
                }
            }
            // Ohne Kopie: Geht auch die letzte nicht, verwirft der Aufrufer
            // die ganze Schätzung.
            let free_at = est.free_at;
            estimate_step(view, places, world, last, bindings, est, false, depth)?;
            if est.free_at != free_at {
                return None;
            }
        }
        StepDef::SubTask { task, pass } => {
            if depth >= MAX_SUBTASK_DEPTH {
                return None;
            }
            let spec = task_spec(world, task)?;
            let money = view.money.map(|m| m - est.price);
            if !task_conditions_hold(
                &spec.def.conditions,
                &view.needs,
                view.role,
                money,
                view.owes_rent,
            ) {
                return None;
            }
            let mut sub = BTreeMap::new();
            for (name, reference) in pass {
                sub.insert(name.clone(), lookup(bindings, reference)?);
            }
            for (name, source) in &spec.def.bind_at_start {
                let value = resolve_binding_source(
                    world,
                    &view.routes(places),
                    source,
                    est.pos,
                    est.clock,
                    view.known,
                    view.visited,
                    view.role,
                    view.job.map(|j| j.object),
                    &|source| own_goods(world, &est.actor(view), view.known, source),
                )?;
                sub.insert(name.clone(), value);
            }
            estimate_steps(
                view,
                places,
                world,
                &spec.def.steps,
                &mut sub,
                est,
                false,
                depth + 1,
            )?;
            if !shop_conditions_hold(view, places, world, &spec.def.conditions, &sub, &est.visits) {
                return None;
            }
        }
        StepDef::Queue { at, serves, bind } => {
            // Dieselben Funktionen wie die Ausführung (Entwurf #48,
            // Abschnitt 3). Man reiht sich nicht ein, um zu gehen: Ist die
            // geschätzte Wartezeit größer als die Geduld oder die Schlange
            // voll, ist der Task kein Kandidat.
            let (queue, place, route) = select_queue(
                world,
                est.pos,
                est.clock,
                lookup(bindings, at)?,
                serves,
                &view.routes(places),
            )?;
            if is_full(world, queue) {
                return None;
            }
            let wait = expected_wait_ticks(world, queue, serves);
            if wait > est.patience {
                return None;
            }
            let target = admissible_targets(
                world,
                place,
                serves,
                view.is_staff(places, place),
                &est.actor(view),
            )
            .into_iter()
            .next()?;
            // Kein Anspruch auf einen Slot: Die Reihenfolge regelt die
            // Sammelstelle (`leaf_seen` gilt auch für den folgenden
            // `Interact`).
            let arrival = est.clock + route;
            est.leaf_seen = true;
            est.route_ticks += route;
            est.last_arrival = arrival;
            est.clock = arrival + wait;
            est.worst = est.worst + route + est.patience;
            est.visit(place, arrival, est.clock);
            est.pos = place;
            if let Some(name) = bind {
                bindings.insert(name.clone(), Binding::Object(target.object_id));
            }
            est.queued_objects.insert(target.object_id);
        }
        StepDef::Order { at, .. } => {
            // Auftrag (Issue #54, Entwurf 7.1): ohne Weg und ohne Dauer; Preis
            // aus dem Angebot, Ende der Reparatur für den folgenden `Wait`.
            // Ohne Haushaltskasse, Betrieb oder Deckung nicht anwendbar.
            let Binding::Object(object) = lookup(bindings, at)? else {
                return None;
            };
            view.household.as_ref()?;
            let (price, ready) = crate::craft::order_estimate(world, object, est.clock)?;
            if view.money.is_none_or(|m| m - est.price < price) {
                return None;
            }
            est.leaf_seen = true;
            est.price += price;
            est.order_ready = Some((object, ready));
        }
    }
    Some(())
}

/// Rückt die Schätzung um den Weg `route` nach `place` und die Dauer von
/// `interaction` samt Zuschlag `extra` vor. `None`, ohne etwas zu ändern, wenn der Agent dort erst
/// nach seiner Weckzeit ankäme.
#[allow(clippy::too_many_arguments)]
fn advance_estimate(
    view: &AgentView,
    places: &PlaceIndex,
    est: &mut TaskEstimate,
    interaction: &city_content::Interaction,
    place: PlaceId,
    route: u64,
    extra: u64,
    claimable: bool,
) -> Option<()> {
    let arrival = est.clock + route;
    // Wecker und Weckreiz wie bei Ein-Schritt-Tasks: Ankunft nach der
    // Weckzeit ergäbe nur einen Tick.
    let need_wake = need_wake_time(
        &interaction.wake_below,
        interaction,
        &view.needs,
        &view.rates,
        view.now,
    );
    let alarm = interaction
        .ends_before_work
        .then(|| alarm_at(view, places, place))
        .flatten()
        .into_iter()
        .chain(need_wake)
        .min();
    if alarm.is_some_and(|alarm| arrival >= alarm) {
        return None;
    }
    if !est.leaf_seen && claimable {
        est.claim_route_ticks = Some(route);
    }
    est.leaf_seen = true;
    est.route_ticks += route;
    est.last_arrival = arrival;
    est.clock = arrival + expected_ticks(interaction) + extra;
    est.worst = est.worst + route + interaction.duration.max_ticks() + extra;
    est.visit(place, arrival, est.clock);
    est.pos = place;
    Some(())
}

/// Score-Formel aus dem Projektplan für einen Task (Werbung und Tags der
/// Interaktion bzw. des Tasks). Den Geldkosten-Term setzt der Aufrufer in `c`
/// (Preis der Interaktion bzw. Summe der `Interact`-Schritte, Notiz 0019).
/// `household_urgency`: Dringlichkeit des Terms „household“ (Issue #52).
/// `own_role`: Der Task verlangt die eigene Rolle (`HasRole`). Als Pflicht zählt
/// er überall, sonst nur, wo der Agent Personal ist (Issue #79).
#[allow(clippy::too_many_arguments)]
fn score_task(
    view: &AgentView,
    curves: &NeedCurves,
    advertises: &BTreeMap<String, i32>,
    tags: &[String],
    is_duty: bool,
    own_role: bool,
    alarm: Option<SimTime>,
    household_urgency: f32,
    mut c: CandidateScore,
) -> CandidateScore {
    let rules = view.decision;
    let on_duty = is_duty && (c.is_staff || own_role);
    // Minuten im harten Arbeitsblock; vor der Schicht 0, sobald es Zeit ist
    // aufzubrechen (Weg plus Vorlauf, Notiz 0013).
    let in_shift = view.block.and_then(|(block, start)| {
        (block.kind == BlockKind::Work && block.hardness == BlockHardness::Hard)
            .then(|| ((view.now - start) / SimTime::TICKS_PER_MINUTE) as u16)
    });
    // Dieselbe Aufbruchszeit, zu der Untätige geweckt werden; ohne bekannten
    // Weg zum Arbeitsplatz der Weg zu diesem Kandidaten.
    let leaving_for_shift = in_shift.is_none()
        && match (view.departure, view.next_shift) {
            (Some(departure), _) => view.now >= departure,
            (None, Some(shift)) => view.now + c.route_ticks + DUTY_LEAD_TICKS >= shift,
            (None, None) => false,
        };
    let duty_minutes = in_shift.or(leaving_for_shift.then_some(0));
    for (need, &advertised) in advertises {
        if need == DUTY_PRESSURE {
            if on_duty {
                let minutes = duty_minutes;
                c.duty = view.personality.need_weight(DUTY_PRESSURE)
                    * duty_urgency(minutes, false, rules)
                    * advertised as f32;
            }
            continue;
        }
        // Haushaltsaufgaben (Issue #52, Entwurf 5.8): kein Bedürfnis des
        // Agenten, sondern Werbung mal Gewissenhaftigkeit mal Dringlichkeit
        // der Aufgabe; zählt als Anlass.
        if need == HOUSEHOLD_PRESSURE {
            let weight = view.personality.need_weight(HOUSEHOLD_PRESSURE);
            let gain = (advertised as f32).max(0.0);
            c.need_terms.push(NeedTerm {
                need: need.clone(),
                value: 0.0,
                urgency: household_urgency,
                weight,
                gain,
                score: weight * household_urgency * gain,
            });
            continue;
        }
        let (Some(curve), Some(&value)) = (curves.0.get(need), view.needs.values.get(need)) else {
            continue; // unbekanntes Bedürfnis (z. B. „travel“) bewertet M1 nicht
        };
        let urgency = curve.urgency_at(value);
        let weight = view.personality.need_weight(need);
        let gain = (advertised as f32).min(100.0 - value).max(0.0);
        c.need_terms.push(NeedTerm {
            need: need.clone(),
            value,
            urgency,
            weight,
            gain,
            score: weight * urgency * gain,
        });
    }
    let need_score = c.need_terms.iter().map(|t| t.score).sum::<f32>();
    // Status-Effekte (Issue #57): der größte Faktor unter den Tags des
    // Kandidaten auf den Bedürfnisanteil; Weg, Plan und Pflicht bleiben.
    c.status_bonus = tags
        .iter()
        .filter_map(|t| view.status_factors.get(t).copied())
        .reduce(f32::max)
        .map_or(0.0, |factor| (factor - 1.0) * need_score);
    c.route_cost =
        rules.route_cost_per_minute * (c.route_ticks as f32 / SimTime::TICKS_PER_MINUTE as f32);
    c.plan_penalty = match view.block {
        Some((block, _)) if !tags.iter().any(|t| block.allowed_tags.contains(t)) => {
            match block.hardness {
                // Der Weg zur Schicht beginnt noch im Block davor.
                _ if on_duty && leaving_for_shift => 0.0,
                BlockHardness::Hard => rules.plan_penalty_hard,
                BlockHardness::Soft => rules.plan_penalty_soft,
                BlockHardness::Open => rules.plan_penalty_open,
            }
        }
        _ => 0.0,
    };
    // Notdusche (Issue #54, Nachtrag zu Notiz 0022): Wer in der harten
    // Schlafenszeit mit Hygiene unter `NIGHT_HYGIENE_FLOOR` wach ist (Weckreiz
    // aus `bed.sleep`), darf sich waschen. Sonst bliebe die Hygiene bis zum
    // Morgen unter 10, wenn die Morgendusche ausfiel und der Abend im Bett
    // begann.
    if c.plan_penalty > 0.0
        && matches!(view.block, Some((block, _))
            if block.kind.is_bedtime() && block.hardness == BlockHardness::Hard)
        && c.need_terms
            .iter()
            .any(|t| t.need == HYGIENE_NEED && t.value < NIGHT_HYGIENE_FLOOR && t.gain > 0.0)
    {
        c.plan_penalty = 0.0;
    }
    // Interaktionen mit Wecker enden rechtzeitig vor der Schicht; sie gelten
    // als Verstoß gegen den harten Arbeitsblock, wenn bis zum Wecken weniger
    // als `MIN_ALARM_WINDOW_TICKS` blieben (Notiz 0012). Alles andere, was
    // über den Aufbruch hinaus liefe, bietet `score_agent` gar nicht erst an
    // (Notiz 0013).
    let too_short =
        alarm.is_some_and(|alarm| view.now + c.route_ticks + MIN_ALARM_WINDOW_TICKS > alarm);
    if !is_duty && too_short {
        c.plan_penalty = c.plan_penalty.max(rules.plan_penalty_hard);
    }
    // Schlafenszeit (Notiz 0014): Wer nachts aufwacht, legt sich wieder hin,
    // auch wenn die Energie dafür kaum noch zählt.
    c.plan_bonus = match view.block {
        Some((block, _))
            if block.kind.is_bedtime()
                && block.hardness == BlockHardness::Hard
                && tags.iter().any(|t| t == SLEEP_TAG) =>
        {
            PLAN_BONUS_BEDTIME
        }
        // Morgenroutine (Notiz 0022): Die tägliche Dusche gehört an den
        // Morgen, auch wenn die Hygiene noch nicht spürbar fehlt.
        Some((block, _))
            if block.kind == BlockKind::MorningRoutine
                && tags.iter().any(|t| t == MORNING_TAG)
                && primary_terms(rules, &c, advertises).any(|(t, advertised)| {
                    t.gain >= rules.morning_min_gain_share * advertised as f32
                }) =>
        {
            rules.plan_bonus_morning
        }
        _ => 0.0,
    };
    c.preference += view.personality.preference(tags, rules.preference_points);
    c.total = need_score + c.duty - c.route_cost - c.plan_penalty + c.plan_bonus + c.preference
        - c.money_cost
        - c.abort_penalty
        + c.event_bonus
        + c.status_bonus;
    c
}

/// Anlass (Notiz 0017): Angeboten wird nur, was ein spürbares Hauptbedürfnis
/// bedient (Dringlichkeit mindestens `min_occasion_urgency`, Hauptbedürfnis
/// nach `primary_need_share`). Ausgenommen sind Pflichten, Interaktionen ohne
/// bewertetes Bedürfnis (z. B. Reisen) und Tasks mit Planbonus: Schlaf in der
/// Schlafenszeit (Notiz 0014), Körperpflege in der Morgenroutine (Notiz 0022).
fn has_occasion(
    rules: &DecisionBalance,
    c: &CandidateScore,
    advertises: &BTreeMap<String, i32>,
) -> bool {
    if c.duty > 0.0 || c.plan_bonus > 0.0 {
        return true;
    }
    let mut primary = primary_terms(rules, c, advertises).peekable();
    // Kein bewertetes Bedürfnis mit beworbenem Gewinn: kein Anlass nötig.
    if primary.peek().is_none() {
        return true;
    }
    primary.any(|(t, _)| t.urgency >= rules.min_occasion_urgency)
}

/// Steht schon vor der Schätzung fest, dass [`has_occasion`] eine Aufgabe oder Interaktion
/// ohne Pflicht mit diesen Tags und dieser Werbung ablehnt? Dringlichkeit und Werbung hängen nicht vom Weg ab. Nur eine
/// Abkürzung: Kann ein Planbonus gelten, entscheidet erst die Bewertung.
fn lacks_occasion(
    view: &AgentView,
    curves: &NeedCurves,
    tags: &[String],
    advertises: &BTreeMap<String, i32>,
    household_urgency: f32,
) -> bool {
    if (tags.iter()).any(|t| t == SLEEP_TAG || t == MORNING_TAG) {
        return false;
    }
    let rules = view.decision;
    // Größter beworbener Gewinn insgesamt und unter den spürbaren Bedürfnissen.
    let (mut largest, mut largest_felt) = (0, None);
    for (need, &advertised) in advertises {
        let urgency = match need.as_str() {
            DUTY_PRESSURE => continue,
            HOUSEHOLD_PRESSURE => household_urgency,
            _ => match (curves.0.get(need), view.needs.values.get(need)) {
                (Some(curve), Some(&value)) => curve.urgency_at(value),
                _ => continue,
            },
        };
        largest = largest.max(advertised);
        let unnoticed = urgency < rules.min_occasion_urgency;
        if !unnoticed {
            largest_felt = largest_felt.max(Some(advertised));
        }
    }
    // Kein Hauptbedürfnis (`primary_need_share`) ist spürbar.
    largest > 0
        && largest_felt.is_none_or(|a| (a as f32) < rules.primary_need_share * largest as f32)
}

/// Bewertete Hauptbedürfnisse eines Kandidaten mit ihrem beworbenen Gewinn:
/// mindestens `primary_need_share` des größten beworbenen Gewinns (Notiz
/// 0017).
fn primary_terms<'a>(
    rules: &DecisionBalance,
    c: &'a CandidateScore,
    advertises: &'a BTreeMap<String, i32>,
) -> impl Iterator<Item = (&'a NeedTerm, i32)> + 'a {
    let share = rules.primary_need_share;
    let advertised = |t: &NeedTerm| advertises.get(&t.need).map_or(0, |&a| a);
    let largest = c.need_terms.iter().map(advertised).max().unwrap_or(0);
    c.need_terms
        .iter()
        .map(move |t| (t, advertised(t)))
        .filter(move |&(_, a)| largest > 0 && a as f32 >= share * largest as f32)
}

/// Hilft der Kandidat einem Bedürfnis unter `pre_shift_floor` wirklich ab,
/// also um mindestens `pre_shift_min_gain` (Notiz 0053)?
fn relieves_before_shift(rules: &DecisionBalance, c: &CandidateScore) -> bool {
    c.total > 0.0
        && c.need_terms.iter().any(|t| {
            PRE_SHIFT_NEEDS.contains(&t.need.as_str())
                && t.value < rules.pre_shift_floor
                && t.gain >= rules.pre_shift_min_gain
        })
}

/// Bringt der Kandidat einem der [`PRE_SHIFT_NEEDS`] überhaupt etwas?
fn serves_pre_shift_need(c: &CandidateScore) -> bool {
    c.need_terms
        .iter()
        .any(|t| PRE_SHIFT_NEEDS.contains(&t.need.as_str()) && t.score > 0.0)
}

/// Beginnt der Kandidat einen Schritt eines Gelegenheitsjobs?
fn is_gig(c: &CandidateScore) -> bool {
    gig::first_step(&c.task_id).is_some()
}

/// Muss ein Gelegenheitsjob warten, weil eines der [`PRE_SHIFT_NEEDS`] unter
/// `pre_shift_floor` liegt und ein Kandidat ihm abhilft? Schon Händewaschen
/// zählt, denn die Startwohnung hat keine Dusche. Ohne Abhilfe wartet der Job
/// nicht: Wer Hunger und kein Geld hat, muss es verdienen können.
fn relief_first(rules: &DecisionBalance, candidates: &[CandidateScore]) -> bool {
    let relieves = |c: &CandidateScore| {
        c.total > 0.0
            && c.need_terms.iter().any(|t| {
                PRE_SHIFT_NEEDS.contains(&t.need.as_str())
                    && t.value < rules.pre_shift_floor
                    && t.score > 0.0
            })
    };
    candidates.iter().any(is_gig) && candidates.iter().any(relieves)
}

/// Objekte nach Ort, je Ort aufsteigend nach `ObjectId` (gepflegter Index,
/// siehe [`ObjectsByPlace`]).
fn objects_by_place(world: &World) -> &BTreeMap<PlaceId, Vec<(ObjectId, Entity)>> {
    &world.resource::<ObjectsByPlace>().0
}

fn evaluate(
    world: &World,
    id: AgentId,
    entity: Entity,
    objects: &BTreeMap<PlaceId, Vec<(ObjectId, Entity)>>,
) -> Evaluation {
    let now = world.resource::<Clock>().now;
    let places = world.resource::<PlaceIndex>();
    let plans = world.get::<DayPlans>(entity);
    let block_with_times = |b: &'_ PlanBlock, at: SimTime| {
        let day_start = SimTime(at.day() * SimTime::TICKS_PER_DAY);
        let start = day_start + u64::from(b.start_minute) * SimTime::TICKS_PER_MINUTE;
        let end = day_start + u64::from(b.end_minute) * SimTime::TICKS_PER_MINUTE;
        (start, end)
    };
    let mut block = plans.and_then(|p| p.block_at(now)).map(|b| {
        let (start, end) = block_with_times(b, now);
        (b, start, end)
    });
    let mut eval = Evaluation {
        id,
        entity,
        busy_until: world.get::<ActiveInteraction>(entity).map(|a| a.ends_at),
        by_hand: crate::player::by_hand(world, entity),
        executing: world
            .get::<CurrentTask>(entity)
            .is_some_and(CurrentTask::awaits_execution),
        access: AccessContext::default(),
        candidates: Vec::new(),
        block: block.map(|(b, ..)| (b.kind, b.hardness)),
        block_end: block.map(|(.., end)| end),
        departure: None,
        declines: Vec::new(),
        slot_free_at: None,
        pre_shift_recheck: false,
        forced: None,
    };
    if eval.busy_until.is_some() || eval.by_hand || eval.executing {
        return eval;
    }
    // Laden geschlossen (Issue #51, Entwurf 7.3): Kundschaft ohne Task geht
    // hinaus, ohne Bewertung. Zugestellte Ereignisse werden abgelehnt.
    if let Some(exit) = crate::business::must_leave(world, id, entity) {
        eval.forced = Some(TaskChoice {
            task_id: SHOP_LEAVE_TASK.to_owned(),
            bindings: BTreeMap::from([("exit".to_owned(), Binding::Place(exit))]),
            first_target: None,
        });
        eval.access = agent_access(world, entity);
        if let Some(inbox) = world.get::<Inbox>(entity) {
            eval.declines = inbox.0.iter().map(SimEvent::key).collect();
        }
        return eval;
    }
    let Some(needs) = world.get::<Needs>(entity) else {
        return eval;
    };
    let role = agent_role(world, entity);
    let staff = staff_role(world, entity);
    let known = world.get::<KnownPlaces>(entity);
    let location = world.get::<Location>(entity).map(|l| l.place);
    // Auftrag vor dem Zugang (Issue #54): Seine Orte gehen in den Kontext,
    // bevor das Wegegedächtnis entsteht.
    let job = crate::craft::job_view(world, id);
    let job_places = crate::craft::job_places(world, id);
    let access = access_context(
        places,
        world.resource::<PlaceLocks>(),
        world.resource::<CustomerHoursView>(),
        location,
        known,
        staff,
        household::home_lacking_of(world, entity),
        &job_places,
    );
    let access_without_job = (!job_places.is_empty()).then(|| {
        access_context(
            places,
            world.resource::<PlaceLocks>(),
            world.resource::<CustomerHoursView>(),
            location,
            known,
            staff,
            access.home_lacking.clone(),
            &[],
        )
    });
    let route_memo = RouteMemo::new(&access);
    let next_shift = plans.and_then(|p| p.next_shift_start(now));
    let departure = next_shift
        .zip(role.and_then(|(r, _)| r.workplace))
        .zip(location)
        .and_then(|((shift, work), here)| {
            let route = Routes::with_memo(places, &access, &route_memo).ticks(here, work)?;
            Some(SimTime::from_ticks(
                shift.ticks().saturating_sub(route + DUTY_LEAD_TICKS),
            ))
        });
    // Der Wecker vor der Schicht beendet den Schlafblock: Ab der Weckzeit von
    // hier aus gilt schon die anschließende Morgenroutine (Notiz 0015).
    let alarm = departure.map(|d| {
        SimTime::from_ticks(
            d.ticks()
                .saturating_sub(WAKE_BUFFER_TICKS - DUTY_LEAD_TICKS),
        )
    });
    if let Some((b, _, end)) = block
        && b.kind == BlockKind::Sleep
        && alarm.is_some_and(|alarm| now >= alarm)
        && let Some(morning) = plans
            .and_then(|p| p.block_at(end))
            .filter(|m| m.kind == BlockKind::MorningRoutine)
    {
        let (start, end) = block_with_times(morning, end);
        block = Some((morning, start, end));
        eval.block = Some((morning.kind, morning.hardness));
        eval.block_end = Some(end);
    } else if let Some((b, _, end)) = block
        && b.kind == BlockKind::Sleep
        && let Some(alarm) = alarm.filter(|&alarm| alarm < end)
        && plans
            .and_then(|p| p.block_at(end))
            .is_some_and(|m| m.kind == BlockKind::MorningRoutine)
    {
        // Wer vor dem Wecker schon wach und untätig ist, wacht mit ihm auf,
        // sonst verstriche ein Teil der Morgenroutine ungenutzt (Notiz 0053).
        eval.block_end = Some(alarm);
    }
    let rates = agent_rates(world, entity);
    let household_id = world.get::<HouseholdMember>(entity).map(|m| m.0);
    let decision = &world.resource::<DecisionRules>().0;
    let view = AgentView {
        id,
        now,
        decision,
        needs: needs_at(needs, now, &rates, &NeedGains::new()),
        personality: world
            .get::<Personality>(entity)
            .copied()
            .unwrap_or_default(),
        location,
        known,
        visited: world.get::<VisitedPlaces>(entity),
        role,
        staff_role: staff,
        block: block.map(|(b, start, _)| (b, start)),
        next_shift,
        departure,
        bedtime_end: plans.and_then(|p| p.bedtime_end(now)),
        access,
        route_memo,
        penalties: world.get::<TaskPenalties>(entity),
        money: household_balance(world, entity),
        household: household_account(world, entity),
        members: household_members(world, entity),
        pantry_need: household_id.map_or(0, |hh| pantry_need(world, hh)),
        // Mit Wohnung wie `pantry_need`; von Hand gesteuert bewertet sich niemand.
        food_bank_need: household::food_bank_need_of(world, entity),
        housed: household::housed(world, entity),
        owes_rent: owes_rent(world, entity),
        household_id,
        pantry_stock: match household_id {
            Some(hh) if world.resource::<ChoreRules>().tracks_pantry => pantry_stock(world, hh),
            _ => 0,
        },
        carried: held_in_world(world, id, &[]),
        capacity: CarryCapacity::of(world, entity),
        rates,
        rights: ActorRights::of(world, id),
        statuses: crate::status::active_ids(world, entity),
        status_factors: crate::status::utility_factors(world, entity),
        job,
        job_places,
        access_without_job,
        home_by: HomeBy::of(world, entity, known.and_then(|k| k.home)),
    };
    (eval.candidates, eval.slot_free_at) = {
        crate::trace_span!("decide_score_candidates");
        score_agent(&view, places, objects, world)
    };
    // Zugestellte Ereignisse (Issue #48): je Ereignis ein Kandidat, oder es
    // wird abgelehnt.
    if let Some(inbox) = world.get::<Inbox>(entity) {
        for event in &inbox.0 {
            match event_candidate(&view, entity, places, world, event) {
                Some(c) => eval.candidates.push(c),
                None => eval.declines.push(event.key()),
            }
        }
        sort_candidates(&mut eval.candidates);
    }
    // Auftrag zugeteilt (Issue #54, Entwurf 6.3, W1): Ist `craft.job`
    // Kandidat mit positivem Score, fällt die Bereitschaft aus der Wahl. Ist
    // er gerade nicht schätzbar, bleibt sie, und der Ablauf holt den Auftrag
    // zurück.
    if view.job.is_some_and(|j| j.assigned)
        && eval
            .candidates
            .iter()
            .any(|c| c.task_id == crate::craft::CRAFT_JOB_TASK && c.total > 0.0)
    {
        let interactions = &world.resource::<ObjectCatalog>().interactions;
        eval.candidates.retain(|c| {
            !interactions
                .get(&c.interaction_id)
                .is_some_and(|i| i.tags.iter().any(|t| t == crate::craft::STANDBY_TAG))
        });
    }
    // Pause des Handwerkers (Notiz 0077): Wer hungrig ist und in der Werkstatt
    // essen kann, beginnt vorher keine Arbeit. Trinken und Toilette bleiben in
    // der Wahl. Ein zugeteilter Auftrag wartet so lange.
    if view.in_hard_work_block()
        && let Some((role, _)) = role
        && let Some(&hunger) = view.needs.values.get("hunger")
        && crate::craft::takes_meal_break(world, &role.role_id, hunger)
        && eval.candidates.iter().any(|c| {
            c.total > 0.0
                && c.free_at.is_none()
                && location == Some(c.place)
                && (world.resource::<ObjectCatalog>().interactions)
                    .get(&c.interaction_id)
                    .is_some_and(|i| crate::craft::is_workshop_meal(world, c.place, &i.tags))
        })
    {
        eval.candidates.retain(|c| c.duty <= 0.0);
    }
    // Gelegenheitsjobs (Issue #170) warten, bis er sich um sich selbst gekümmert hat.
    let before_shift = block.is_some_and(|(b, ..)| b.kind == BlockKind::MorningRoutine)
        && departure.is_some_and(|departure| now < departure);
    if before_shift || relief_first(decision, &eval.candidates) {
        eval.candidates.retain(|c| !is_gig(c));
    }
    // Vorrang vor der Schicht (Notiz 0053): In der Stunde vor dem Aufbruch
    // zählt nur, was einem Bedürfnis unter der Schwelle wirklich abhilft,
    // solange es so etwas gibt.
    if block.is_some_and(|(b, ..)| b.kind == BlockKind::MorningRoutine)
        && alarm.is_some_and(|alarm| now >= alarm)
        && departure.is_some_and(|departure| now < departure)
    {
        let curves = &world.resource::<NeedCurves>().0;
        eval.pre_shift_recheck = PRE_SHIFT_NEEDS.iter().any(|&need| {
            curves
                .get(need)
                .zip(view.needs.values.get(need))
                .is_some_and(|(curve, &v)| curve.urgency_at(v) >= decision.min_occasion_urgency)
        });
        if eval
            .candidates
            .iter()
            .any(|c| relieves_before_shift(decision, c))
        {
            // Rufe gibt es nur im harten Arbeitsblock, hier also keine.
            eval.candidates
                .retain(|c| relieves_before_shift(decision, c));
        } else if PRE_SHIFT_NEEDS.iter().any(|&need| {
            view.needs
                .values
                .get(need)
                .is_some_and(|&v| v < decision.pre_shift_floor)
        }) {
            // Die Abhilfe ist gerade belegt: Freizeit begänne jetzt oft bis
            // zum Aufbruch (Fernsehen bis 60 min) und nähme die Gelegenheit.
            eval.candidates
                .retain(|c| c.total <= 0.0 || serves_pre_shift_need(c));
        }
    }
    // Nach einer Unterbrechung: nur der Ereignis-Task und das Weitermachen
    // (neu beginnen mit den Bindings des Starts); ohne beide alles.
    if let Some(marker) = world.get::<Interrupted>(entity) {
        let restricted: Vec<CandidateScore> = eval
            .candidates
            .iter()
            .filter(|c| {
                c.event.as_ref() == Some(&marker.event)
                    || (c.task_id == marker.resume_task
                        && c.bindings
                            .iter()
                            .filter(|(_, b)| !matches!(b, Binding::Item(_)))
                            .eq(&marker.resume_bindings))
            })
            .cloned()
            .collect();
        if !restricted.is_empty() {
            eval.candidates = restricted;
        }
    }
    eval.access = view.access;
    eval.departure = departure.filter(|&d| d > now);
    eval
}

// ---------------------------------------------------------------------------
// Phasen 2 bis 4: Auswahl, Auflösung der Slot-Konflikte, Start
// ---------------------------------------------------------------------------

/// Gleichartige Kandidaten (Notiz 0030, Issue #65): je Task nur die beste
/// Instanz, also der erste Kandidat der absteigend sortierten Liste; bei
/// gleichem Score die kleinste `ObjectId` (Reihenfolge aus
/// `sort_candidates`, wie die Objektwahl von `tasks::select_object`).
/// Schlüssel sind Task-ID und Ruf: Ereignis-Kandidaten bleiben neben dem
/// gewöhnlichen Kandidaten derselben Task-ID erhalten. So gibt ein zweites
/// gleiches Objekt keinen zweiten Platz in der Auswahl und kein zweites Los.
pub(crate) fn distinct_candidates(mut candidates: Vec<CandidateScore>) -> Vec<CandidateScore> {
    let keep: Vec<bool> = {
        let mut seen: BTreeSet<(&str, Option<&CallKey>)> = BTreeSet::new();
        candidates
            .iter()
            .map(|c| seen.insert((c.task_id.as_str(), c.event.as_ref())))
            .collect()
    };
    let mut keep = keep.into_iter();
    candidates.retain(|_| keep.next().expect("ein Merker je Kandidat"));
    candidates
}

/// Indizes der Auswahl: höchstens [`TOP_CANDIDATES`] mit positivem Score und
/// mindestens dem Anteil `min_share_of_best` des besten. Löscht einer davon
/// kritischen Durst, bleiben nur solche: Der Wurf soll ihn nicht übergehen
/// (Notiz 0022, Issue #203).
fn selection_pool(candidates: &[CandidateScore], rules: &PoolRules) -> Vec<usize> {
    let Some(best) = candidates.first().map(|c| c.total) else {
        return Vec::new();
    };
    let mut pool: Vec<usize> = candidates
        .iter()
        .take(TOP_CANDIDATES)
        .enumerate()
        .filter(|(_, c)| c.total > 0.0 && c.total >= rules.min_share_of_best * best)
        .map(|(i, _)| i)
        .collect();
    let quenches = |&i: &usize| quenches_critical_thirst(rules, &candidates[i]);
    if pool.iter().any(quenches) {
        pool.retain(quenches);
    }
    pool
}

/// Hebt der Kandidat einen Durst unter `critical_thirst` um mindestens
/// `pre_shift_min_gain`?
fn quenches_critical_thirst(rules: &PoolRules, c: &CandidateScore) -> bool {
    c.need_terms.iter().any(|t| {
        t.need == "thirst" && t.value < rules.critical_thirst && t.gain >= rules.pre_shift_min_gain
    })
}

/// Gewichtete Wahl nach Score mit `roll` in `[0, 1)`.
fn weighted_pick(candidates: &[CandidateScore], pool: &[usize], roll: f64) -> usize {
    let sum: f64 = pool.iter().map(|&i| f64::from(candidates[i].total)).sum();
    let mut target = roll * sum;
    for &i in pool {
        let w = f64::from(candidates[i].total);
        if target < w {
            return i;
        }
        target -= w;
    }
    *pool.last().expect("Auswahl ist nicht leer")
}

/// Gleichverteilte Zahl in `[0, 1)` mit 53 Bit.
fn unit_f64(rng: &mut ChaCha8Rng) -> f64 {
    (rng.next_u64() >> 11) as f64 / (1u64 << 53) as f64
}

/// Gleichverteilte Zahl in `[0, 1)` mit 24 Bit.
fn unit_f32(rng: &mut ChaCha8Rng) -> f32 {
    (rng.next_u64() >> 40) as f32 / (1u64 << 24) as f32
}

/// Aktionswahl in `SimSet::Decide` für alle in diesem Tick geweckten Agenten.
pub fn decide_actions(world: &mut World) {
    let now = world.resource::<Clock>().now;
    let due = world.resource::<DueAgents>().0.clone();
    if due.is_empty() {
        return;
    }
    let logging = world.resource::<DecisionLogging>().0;

    // Phase 1: nur lesend; `due` ist bereits nach AgentId sortiert.
    let evaluations: Vec<Evaluation> = {
        crate::trace_span!("decide_evaluate");
        let world_ref: &World = world;
        let objects = {
            // Seit dem gepflegten Index nur noch ein Ressourcenzugriff; der
            // Span bleibt allein für den Vergleich mit dem Vorher-Profil in
            // `docs/perf/m1.md` (Issue #42).
            crate::trace_span!("decide_objects_by_place");
            objects_by_place(world_ref)
        };
        let index = &world_ref.resource::<AgentIndex>().0;
        due.iter()
            .filter_map(|id| index.get(id).map(|&e| (*id, e)))
            .filter(|&(_, e)| world_ref.get::<Agent>(e).is_some())
            .map(|(id, e)| {
                crate::trace_span!("decide_evaluate_agent");
                evaluate(world_ref, id, e, objects)
            })
            .collect()
    };

    // Phase 2: Auswahl sequentiell nach AgentId.
    let picks: Vec<Pick> = {
        crate::trace_span!("decide_pick");
        evaluations
            .into_iter()
            .filter_map(|eval| pick_one(world, now, eval))
            .collect()
    };

    // Phase 3: zuerst die Haushaltsaufgaben (je Haushalt eine Bewerbung,
    // Issue #52), dann die Slots unter den übrigen Picks.
    let chore_winners = household::resolve_household_claims(
        picks
            .iter()
            .filter_map(|p| p.chore.map(|claim| (p.id, claim))),
    );
    let chore_lost = |p: &Pick| {
        p.chore
            .is_some_and(|claim| chore_winners.get(&claim.household) != Some(&p.id))
    };
    let winners = resolve_claims(now, picks.iter().filter(|p| !chore_lost(p)));

    // Phase 4: Anwenden sequentiell nach AgentId.
    crate::trace_span!("decide_apply");
    for pick in picks {
        // Tasks ohne Slot im ersten Schritt konkurrieren um keinen Slot.
        let unclaimed = pick.claim().is_some_and(|c| c.claim_route_ticks.is_none());
        let claim = if chore_lost(&pick) {
            Claim::ChoreLost
        } else if unclaimed || winners.contains(&pick.id) {
            Claim::Won
        } else {
            Claim::SlotLost
        };
        apply_pick(world, now, pick, claim, logging);
    }
}

/// Ergebnis der Auflösung für einen Pick mit Kandidat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Claim {
    Won,
    /// Slot ging an einen anderen Agenten.
    SlotLost,
    /// Haushaltsaufgabe ging an ein anderes Mitglied (Issue #52).
    ChoreLost,
}

/// Auswahl eines Agenten, bevor Konflikte aufgelöst sind.
struct Pick {
    id: AgentId,
    entity: Entity,
    access: AccessContext,
    /// Kandidaten nach dem Zusammenfassen ([`distinct_candidates`]).
    candidates: Vec<CandidateScore>,
    /// Anzahl der bewerteten Kandidaten vor dem Zusammenfassen
    /// (`Decision::considered`).
    considered: usize,
    block: Option<(BlockKind, BlockHardness)>,
    block_end: Option<SimTime>,
    departure: Option<SimTime>,
    slot_free_at: Option<SimTime>,
    pre_shift_recheck: bool,
    chosen: Option<usize>,
    roll: Option<f64>,
    /// Ereignisse mit ungültigem Kandidaten (abzulehnen).
    declines: Vec<CallKey>,
    /// Task ohne Bewertung (`shop.leave`, Issue #51).
    forced: Option<TaskChoice>,
    /// Bewerbung um eine Haushaltsaufgabe (gewählter Task mit `household`,
    /// Issue #52).
    chore: Option<household::HouseholdClaim>,
}

impl Pick {
    fn claim(&self) -> Option<&CandidateScore> {
        self.chosen.map(|i| &self.candidates[i])
    }
}

/// Zählt die Weckung und wählt gewichtet einen Kandidaten. Von Hand Gesteuerte, Reisende
/// und Beschäftigte wählen nicht (`None`).
fn pick_one(world: &mut World, now: SimTime, eval: Evaluation) -> Option<Pick> {
    let Evaluation {
        id,
        entity,
        busy_until,
        executing,
        access,
        by_hand,
        candidates,
        block,
        block_end,
        departure,
        declines,
        slot_free_at,
        pre_shift_recheck,
        forced,
    } = eval;

    {
        let counter = {
            let mut c = world.resource_mut::<WakeCounter>();
            c.0 += 1;
            c.0
        };
        if let Some(mut stats) = world.get_mut::<WakeStats>(entity) {
            stats.wakes += 1;
            stats.last_order = counter;
        }
    }

    // Von Hand gesteuert: kein Zufallswurf, keine neue Weckung, kein Protokolleintrag.
    // Unterwegs oder wartend: Das verarbeitet `execution::advance_tasks`.
    if by_hand || executing {
        return None;
    }

    // Läuft eine Interaktion, weckt ihr Abschluss den Agenten (TaskEnded),
    // spätestens die Höchstdauer des Tasks.
    if let Some(ends_at) = busy_until {
        let wake = interaction_wake(world.get::<CurrentTask>(entity), ends_at, now);
        schedule_wake(world, id, entity, wake);
        return None;
    }

    // Je Task die beste Instanz (Notiz 0030). Nach der Einschränkung nach
    // einer Unterbrechung (`evaluate`); der beste Kandidat bleibt immer
    // erhalten, die Auswahl ist also genau dann leer, wenn sie es vorher war
    // (gleicher Verbrauch an Zufallszahlen).
    let considered = candidates.len();
    let candidates = distinct_candidates(candidates);
    let rules = PoolRules::from(&world.resource::<DecisionRules>().0);
    let pool = selection_pool(&candidates, &rules);
    let (chosen, roll) = if pool.is_empty() || forced.is_some() {
        (None, None)
    } else {
        let mut rng = world
            .get_mut::<AgentRng>(entity)
            .expect("Agent hat AgentRng");
        let roll = unit_f64(&mut rng.0);
        (Some(weighted_pick(&candidates, &pool, roll)), Some(roll))
    };
    // Das gewählte Objekt ist noch belegt: untätig, bis es frei wird oder in
    // der Morgenroutine ein anderes früher. Dann fällt ein neuer Wurf.
    let awaited = chosen.and_then(|i| candidates[i].free_at);
    let chosen = chosen.filter(|_| awaited.is_none());
    let slot_free_at = awaited.into_iter().chain(slot_free_at).min();
    let chore = chosen.and_then(|i| chore_claim(world, entity, now, &candidates[i]));
    Some(Pick {
        id,
        entity,
        access,
        candidates,
        considered,
        block,
        block_end,
        departure,
        slot_free_at,
        pre_shift_recheck,
        chosen,
        roll,
        declines,
        forced,
        chore,
    })
}

/// Bewerbung um die Haushaltsaufgabe, wenn der gewählte Kandidat ein Task
/// mit `household` ist: Ankunft am ersten Ort (Slot-Weg, sonst Weg des
/// Tasks).
fn chore_claim(
    world: &World,
    entity: Entity,
    now: SimTime,
    c: &CandidateScore,
) -> Option<household::HouseholdClaim> {
    let kind = household::task_kind(world, &c.task_id)?;
    let household = world.get::<HouseholdMember>(entity)?.0;
    Some(household::HouseholdClaim {
        household,
        kind,
        arrival: now + c.claim_route_ticks.unwrap_or(c.route_ticks),
    })
}

/// Je Slot oder Gegenstand gewinnt die früheste geschätzte Ankunft, bei
/// Gleichstand die kleinere `AgentId` (Projektplan „Reservierung und Warteschlangen“).
fn resolve_claims<'a>(
    now: SimTime,
    picks: impl IntoIterator<Item = &'a Pick>,
) -> BTreeSet<AgentId> {
    let mut best: BTreeMap<ReservationKey, (SimTime, AgentId)> = BTreeMap::new();
    for pick in picks {
        let Some((c, route)) = pick
            .claim()
            .and_then(|c| c.claim_route_ticks.map(|r| (c, r)))
        else {
            continue;
        };
        let bid = (now + route, pick.id);
        let key = match c.item {
            Some(item) => item.into(),
            None => SlotKey::new(c.object_id, c.slot.clone()).into(),
        };
        best.entry(key)
            .and_modify(|b| *b = (*b).min(bid))
            .or_insert(bid);
    }
    best.into_values().map(|(_, id)| id).collect()
}

fn apply_pick(world: &mut World, now: SimTime, pick: Pick, claim: Claim, logging: bool) {
    let Pick {
        id,
        entity,
        access,
        candidates,
        considered,
        block,
        block_end,
        departure,
        slot_free_at,
        pre_shift_recheck,
        chosen,
        roll,
        declines,
        forced,
        chore,
    } = pick;

    // Mängelmeldung (Issue #54, Entwurf 4.1): Wer wählt, ist wach und
    // bemerkt Defekte in der Einheit, zu der er gehört.
    crate::maintenance::report_on_pick(world, id, entity, now);

    // Die Marke nach einer Unterbrechung gilt nur für diese Wahl; ungültige
    // Ereignis-Kandidaten werden abgelehnt (Issue #48).
    world.entity_mut(entity).remove::<Interrupted>();
    for key in &declines {
        events::decline(world, id, entity, key);
    }
    let chosen_event = chosen.and_then(|i| candidates[i].event.clone());

    // Untätige wachen spätestens zum Blockwechsel oder zum Aufbruch auf.
    let until_block_end = |t: SimTime| {
        [block_end, departure]
            .into_iter()
            .flatten()
            .fold(t, SimTime::min)
            .max(now + 1)
    };
    let trigger_for = |t: SimTime, otherwise: DecisionTrigger| {
        if block_end == Some(t) {
            DecisionTrigger::PlanBlockChanged
        } else if departure == Some(t) {
            DecisionTrigger::ShiftDeparture
        } else {
            otherwise
        }
    };

    // Auslöser dieser Entscheidung, gelesen vor dem Start: Endet oder bricht
    // ein Task schon in `begin_task` ab, setzen `finish_task` bzw.
    // `abort_task` bereits den Auslöser der nächsten.
    let trigger = world.get::<DecisionLog>(entity).map(|log| log.next_trigger);

    // Freizeit (Issue #246, Notiz 0067): Wer nichts Lohnendes findet und auf nichts wartet,
    // steht nicht herum, wo er zuletzt war.
    let idler = pastime::Idler {
        id,
        entity,
        access: &access,
        block: block.map(|(kind, _)| kind),
        departure,
        moving: moves_on(world, entity, now.day()),
    };
    // Wer heute auszieht, wartet auf nichts außer Haus (Notiz 0080).
    let waits = || {
        slot_free_at.is_some()
            || pre_shift_recheck
            || household::assigned_idle_recheck_ticks(world, id, entity, now).is_some()
            || collector_idle_recheck_ticks(world, entity, now).is_some()
    };
    let at_leisure = chosen.is_none() && forced.is_none() && (idler.moving || !waits());
    let forced = match at_leisure.then(|| pastime::outing(world, idler)).flatten() {
        Some(outing) => {
            drop_task(world, id, entity);
            Some(outing)
        }
        None => forced,
    };

    let forced_task = (logging && chosen.is_none())
        .then(|| forced.as_ref().map(|f| f.task_id.clone()))
        .flatten();

    // `begin_task` plant die nächste Weckung selbst; sonst geschieht es hier.
    let mut began = false;
    let (outcome, next_wake, next_trigger) = match chosen.map(|i| &candidates[i]) {
        // `shop.leave` (Issue #51) und Freizeit: ohne Wahl gestartet. Scheitert der Start
        // dennoch, die übliche Untätigkeit statt einer Weckung im Folgetick
        // (sonst entartete der Ereignissprung).
        None if forced.is_some() => {
            let choice = forced.expect("geprüft");
            let started = start_choice(world, id, entity, choice, &access);
            match started.0 {
                DecisionOutcome::SlotTaken
                | DecisionOutcome::Unreachable
                | DecisionOutcome::Aborted(_) => {
                    let mut rng = world
                        .get_mut::<AgentRng>(entity)
                        .expect("Agent hat AgentRng");
                    let wait = random_minutes(&mut rng.0, IDLE_MINUTES) * SimTime::TICKS_PER_MINUTE;
                    let next = until_block_end(now + wait);
                    (
                        started.0,
                        next,
                        trigger_for(next, DecisionTrigger::IdleTimeout),
                    )
                }
                _ => {
                    began = true;
                    started
                }
            }
        }
        None => {
            drop_task(world, id, entity);
            let mut rng = world
                .get_mut::<AgentRng>(entity)
                .expect("Agent hat AgentRng");
            let drawn = random_minutes(&mut rng.0, IDLE_MINUTES) * SimTime::TICKS_PER_MINUTE;
            // Wiedervorlage (#105, E11): Eine Zuständige, die ihre Aufgabe
            // jetzt nehmen dürfte, sieht nach wenigen Minuten wieder nach
            // (belegte Auslage, Lieferung). Erst ziehen, dann deckeln: Der
            // Zufallszustand bleibt gleich, nur der Zeitpunkt ändert sich.
            let wait = household::assigned_idle_recheck_ticks(world, id, entity, now)
                .map_or(drawn, |cap| drawn.min(cap));
            // Ebenso der Flaschensammler mit Leergut vor dem Laden (Issue #79).
            let wait =
                collector_idle_recheck_ticks(world, entity, now).map_or(wait, |cap| wait.min(cap));
            // Ebenso vor der Schicht, solange etwas spürbar fehlt (Notiz
            // 0053): Herd, Dusche oder Toilette werden gleich wieder frei.
            let wait = if pre_shift_recheck {
                wait.min(PRE_SHIFT_RECHECK_TICKS)
            } else {
                wait
            };
            // In der Freizeit im Laden nur bis zum Ende des Abschnitts (Notiz 0067).
            let wait = (at_leisure
                .then(|| pastime::recheck_ticks(world, idler))
                .flatten())
            .map_or(wait, |cap| wait.min(cap));
            // Wird das Objekt, auf das er wartet, früher frei, wacht der Agent
            // dann auf (Notiz 0022).
            let next = until_block_end(slot_free_at.map_or(now + wait, |f| f.min(now + wait)));
            (
                DecisionOutcome::Idle,
                next,
                trigger_for(next, DecisionTrigger::IdleTimeout),
            )
        }
        Some(_) if claim != Claim::Won => {
            // Verloren: im Folgetick neu wählen; der Slot ist dann reserviert
            // oder belegt, die Haushaltsaufgabe in Arbeit beim anderen
            // Mitglied; beides fällt aus der Bewertung.
            drop_task(world, id, entity);
            if let Some(key) = &chosen_event {
                events::decline(world, id, entity, key);
            }
            let outcome = if claim == Claim::ChoreLost {
                DecisionOutcome::ChoreTaken
            } else {
                DecisionOutcome::SlotTaken
            };
            (outcome, now + 1, DecisionTrigger::SlotTaken)
        }
        Some(c) => {
            began = true;
            let started = start_candidate(world, id, entity, c, &access);
            // Haushaltsaufgabe begonnen: in Arbeit, erst bei laufendem Task
            // (Issue #52, Entwurf 5.7).
            if let Some(claim) = chore {
                debug_assert!(
                    !matches!(started.0, DecisionOutcome::Completed),
                    "Haushaltsaufgabe ohne laufenden Schritt beendet"
                );
                if matches!(
                    started.0,
                    DecisionOutcome::Started { .. }
                        | DecisionOutcome::Travelling { .. }
                        | DecisionOutcome::Waiting { .. }
                        | DecisionOutcome::Queued { .. }
                        | DecisionOutcome::AwaitingPartners { .. }
                ) {
                    household::on_task_started(world, id, claim, now);
                }
            }
            // Handwerker-Task begonnen: Auftrag unterwegs (Issue #54, Entwurf
            // 6.4), nur bei laufendem Task.
            if matches!(
                started.0,
                DecisionOutcome::Started { .. }
                    | DecisionOutcome::Travelling { .. }
                    | DecisionOutcome::Waiting { .. }
                    | DecisionOutcome::Queued { .. }
                    | DecisionOutcome::AwaitingPartners { .. }
            ) {
                crate::craft::on_task_started(world, id, entity, now);
            }
            // Ereignis-Task begonnen: Ruf angenommen; sonst abgelehnt.
            if let Some(key) = &chosen_event {
                match started.0 {
                    DecisionOutcome::Started { .. }
                    | DecisionOutcome::Travelling { .. }
                    | DecisionOutcome::AwaitingPartners { .. } => {
                        events::accept(world, entity, key);
                    }
                    _ => events::decline(world, id, entity, key),
                }
            }
            started
        }
    };

    if !began {
        schedule_wake(world, id, entity, next_wake);
    }

    let pool_rules = PoolRules::from(&world.resource::<DecisionRules>().0);
    if let (Some(trigger), Some(mut log)) = (trigger, world.get_mut::<DecisionLog>(entity)) {
        log.next_trigger = next_trigger;
        if logging {
            let mut top = candidates;
            top.truncate(LOG_TOP);
            log.push(Decision {
                at: now,
                trigger,
                block,
                candidates: top,
                considered,
                chosen,
                forced: forced_task,
                roll,
                pool_rules,
                outcome,
                next_wake,
            });
        }
    }
}

/// Wahl eines Kandidaten für die Ausführung: Task, Bindings und, wenn um
/// einen Slot konkurriert wurde, das Ziel des ersten Schritts.
fn task_choice(c: &CandidateScore) -> TaskChoice {
    TaskChoice {
        task_id: c.task_id.clone(),
        bindings: c.bindings.clone(),
        first_target: c.claim_route_ticks.map(|_| StepTarget {
            object_id: c.object_id,
            object_entity: c.object_entity,
            interaction_id: c.interaction_id.clone(),
            slot: c.slot.clone(),
            item: c.item,
        }),
    }
}

/// Beginnt den Task eines Kandidaten (Phase 4): Ergebnis, nächste Weckung
/// (plant `begin_task` selbst) und Auslöser der nächsten Entscheidung.
fn start_candidate(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    c: &CandidateScore,
    access: &AccessContext,
) -> (DecisionOutcome, SimTime, DecisionTrigger) {
    start_choice(world, id, entity, task_choice(c), access)
}

/// Beginnt den gewählten Task (Kandidat oder `shop.leave`) wie
/// [`start_candidate`].
fn start_choice(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    choice: TaskChoice,
    access: &AccessContext,
) -> (DecisionOutcome, SimTime, DecisionTrigger) {
    let now = world.resource::<Clock>().now;
    let outcome = begin_task(world, id, entity, choice, access);
    let scheduled = world.get::<SimLod>(entity).map(|l| l.next_wake);
    let wake = |fallback: SimTime| scheduled.unwrap_or(fallback);
    match outcome {
        BeginOutcome::Interacting { ends_at } => (
            DecisionOutcome::Started { ends_at },
            wake((ends_at + 1).max(now + 1)),
            DecisionTrigger::TaskEnded,
        ),
        BeginOutcome::Travelling {
            leg_arrival,
            arrival,
        } => (
            DecisionOutcome::Travelling { arrival },
            wake(leg_arrival),
            DecisionTrigger::TaskEnded,
        ),
        BeginOutcome::Waiting { until } => (
            DecisionOutcome::Waiting { until },
            wake(until),
            DecisionTrigger::TaskEnded,
        ),
        BeginOutcome::AwaitingPartners { until } => (
            DecisionOutcome::AwaitingPartners { until },
            wake(until),
            DecisionTrigger::TaskEnded,
        ),
        BeginOutcome::Queued { until } => (
            DecisionOutcome::Queued { until },
            wake(until),
            DecisionTrigger::TaskEnded,
        ),
        BeginOutcome::Finished => (
            DecisionOutcome::Completed,
            wake(now + 1),
            DecisionTrigger::TaskEnded,
        ),
        BeginOutcome::Aborted(reason) => (
            DecisionOutcome::Aborted(reason),
            wake(now + 1),
            DecisionTrigger::TaskAborted,
        ),
        BeginOutcome::SlotTaken => (
            DecisionOutcome::SlotTaken,
            wake(now + 1),
            DecisionTrigger::SlotTaken,
        ),
        BeginOutcome::Unreachable => (
            DecisionOutcome::Unreachable,
            wake(now + 1),
            DecisionTrigger::TaskAborted,
        ),
    }
}

/// Testhilfe: bewertet den Agenten jetzt und beginnt den Task `task_id`, wenn
/// er ein gültiger Kandidat ist (ohne Zufallswahl und ohne Slot-Konkurrenz).
/// Liefert den Kandidaten und das Ergebnis.
#[cfg(test)]
pub(crate) fn begin_candidate_for_test(
    world: &mut World,
    id: AgentId,
    task_id: &str,
) -> Option<(CandidateScore, DecisionOutcome)> {
    let entity = *world.resource::<AgentIndex>().0.get(&id)?;
    let eval = evaluate(world, id, entity, objects_by_place(world));
    let c = eval.candidates.into_iter().find(|c| c.task_id == task_id)?;
    let (outcome, ..) = start_candidate(world, id, entity, &c, &eval.access);
    Some((c, outcome))
}

/// Testhilfe: alle gültigen Kandidaten des Agenten jetzt (absteigend).
#[cfg(test)]
pub(crate) fn candidates_for_test(world: &World, id: AgentId) -> Vec<CandidateScore> {
    let Some(&entity) = world.resource::<AgentIndex>().0.get(&id) else {
        return Vec::new();
    };
    evaluate(world, id, entity, objects_by_place(world)).candidates
}

/// Testhilfe: die Task-IDs, unter denen der Agent jetzt wählt, die beste zuerst.
#[cfg(test)]
pub(crate) fn pool_for_test(world: &World, id: AgentId) -> Vec<String> {
    let candidates = candidates_for_test(world, id);
    let rules = PoolRules::from(&world.resource::<DecisionRules>().0);
    let pool = selection_pool(&candidates, &rules);
    (pool.iter().map(|&i| candidates[i].task_id.clone())).collect()
}

pub(crate) mod forage;
mod items;
#[cfg(test)]
mod tests;
