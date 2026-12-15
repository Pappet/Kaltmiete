//! Aktionswahl (Utility-AI), Ebene 2 des NPC-Modells (Umsetzungsplan M1,
//! Aufgabe 1.7; Projektplan „Ebene 2: Aktionswahl“, „Erklärbarkeit“,
//! „Identität und Persönlichkeit“).
//!
//! Ein geweckter Agent (Auslöser: Start, Task beendet, Planblock wechselt,
//! Leerlauf abgelaufen) wählt seinen nächsten Task:
//!
//! 1. **Sammeln**, stufenweise: Smart Objects im aktuellen Raum → im Gebäude →
//!    an bekannten Orten (Wohnung, Arbeitsplatz, zuletzt besuchte Orte; jeweils
//!    die ganze Einheit). Unbekannte Läden werden nicht gefunden.
//! 2. **Filtern**: Interaktionsvertrag (Modus, Slot-Bindung, freier Slot,
//!    Objekt-Flags wie `broken`), Erreichbarkeit über den Ortsgraph, Zugang und
//!    Öffnungszeiten **bei Ankunft**, Anlass (ein Hauptbedürfnis der
//!    Interaktion muss spürbar sein, Notiz 0017).
//! 3. **Bewerten**: `Σ w_b · s_b · u_b(Wert_b) · Δ_b − Wegkosten − Planabweichung
//!    + Vorlieben`. `w` kommt aus der Persönlichkeit, `s` (Status-Effekte) ist in
//!    M1 immer 1, `u` ist die Dringlichkeitskurve, `Δ` der beworbene Gewinn
//!    (gedeckelt auf das, was bis 100 fehlt). Pflichtaufgaben der eigenen Rolle
//!    am eigenen Arbeitsplatz bewerten den Pflichtdruck (`needs::duty_urgency`).
//! 4. **Auswählen**: gewichtete Zufallswahl unter den besten drei Kandidaten
//!    (mit positivem Score und mindestens [`MIN_SHARE_OF_BEST`] des besten),
//!    genau ein Wurf aus dem `AgentRng`.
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
//! Die gewählte Aufgabe führt `execution` aus: im aktuellen Raum sofort, sonst
//! nach einer Reise über den Ortsgraph (`execution::CurrentTask`). Während der
//! Reise und der Interaktion entscheidet der Agent nicht neu.

use crate::components::{Agent, Needs, PlayerControlled};
use crate::day_plan::{
    BlockHardness, BlockKind, DayPlans, MORNING_TAG, PlanBlock, Role, RoleCatalog, SLEEP_TAG,
};
use crate::determinism::{StateHasher, agent_rng};
use crate::execution::{
    BeginOutcome, CurrentTask, PlaceLocks, TaskChoice, begin_task, drop_task, schedule_wake,
};
use crate::needs::{DUTY_PRESSURE, NeedGains, NeedRates, duty_urgency, needs_at};
use crate::objects::{
    ActiveInteraction, InteractionContext, InteractionError, ObjectCatalog, ObjectState,
    ObjectsByPlace, SmartObject, WAKE_BUFFER_TICKS, check_interaction_conditions, need_wake_time,
};
use crate::reservations::{Reservations, SlotKey};
use crate::scheduler::{
    AgentIndex, AgentRng, DueAgents, IDLE_MINUTES, WakeCounter, WakeStats, random_minutes,
};
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::{AccessContext, DistrictLayout, NeedDef, PlaceMeta, Registry, RoleDef};
use city_core::{AgentId, ObjectId, PlaceId, SimTime};
use city_nav::Route;
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::Rng;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Wegkosten pro Spielminute Reisezeit.
pub const ROUTE_COST_PER_MINUTE: f32 = 0.2;
/// Planabweichung, wenn kein Tag der Interaktion im aktiven Planblock erlaubt ist.
pub const PLAN_PENALTY_HARD: f32 = 60.0;
pub const PLAN_PENALTY_SOFT: f32 = 20.0;
pub const PLAN_PENALTY_OPEN: f32 = 5.0;
/// Bonus für Schlaf in der Schlafenszeit (harter Schlaf- oder Nachtblock),
/// auch bei voller Energie (Notiz 0014).
pub const PLAN_BONUS_BEDTIME: f32 = 20.0;
/// Bonus für Körperpflege (Tag `morning`) in der Morgenroutine, auch ohne
/// spürbares Bedürfnis (Notiz 0022).
pub const PLAN_BONUS_MORNING: f32 = 20.0;
/// Der Morgenbonus gilt nur, solange ein Hauptbedürfnis noch mindestens
/// diesen Anteil des beworbenen Gewinns aufnehmen kann. Wer an diesem Morgen
/// schon geduscht hat, duscht nicht noch einmal (Notiz 0022).
pub const MORNING_MIN_GAIN_SHARE: f32 = 0.15;
/// Kürzeste sinnvolle Interaktion mit Wecker (Schlaf vor der Schicht, Notiz
/// 0012); bleibt bis zum Wecken weniger, gilt sie als Verstoß gegen die Schicht.
pub const MIN_ALARM_WINDOW_TICKS: u64 = 60 * SimTime::TICKS_PER_MINUTE;
/// Vorlauf vor dem Schichtbeginn zusätzlich zur Wegzeit: So früh bricht ein
/// Beschäftigter zur Pflicht auf (Notiz 0013).
pub const DUTY_LEAD_TICKS: u64 = 5 * SimTime::TICKS_PER_MINUTE;
/// Größe der Auswahl für die gewichtete Zufallswahl.
pub const TOP_CANDIDATES: usize = 3;
/// Kandidaten unter diesem Anteil des besten Scores fallen aus der Auswahl,
/// damit ein knapp positiver dritter Platz nicht regelmäßig gewinnt.
pub const MIN_SHARE_OF_BEST: f32 = 0.5;
/// Vorlieben-Zuschlag bei voller Ausprägung einer Persönlichkeitsachse.
pub const PREFERENCE_POINTS: f32 = 5.0;
/// Hauptbedürfnisse einer Interaktion (Notiz 0017): beworbener Gewinn
/// mindestens dieser Anteil des größten beworbenen Gewinns. Kleinere
/// Nebengewinne (z. B. `social` und `thirst` beim Frühstück) ordnen Kandidaten
/// nur, sie geben keinen Anlass.
pub const PRIMARY_NEED_SHARE: f32 = 0.5;
/// Anlass (Notiz 0017): Ein Kandidat wird nur angeboten, wenn mindestens ein
/// Hauptbedürfnis diese Dringlichkeit erreicht. Sonst würden ein Rest
/// (z. B. `social` beim Frühstück) oder eine Vorliebe allein dieselbe Mahlzeit
/// immer wieder wählen lassen.
pub const MIN_OCCASION_URGENCY: f32 = 0.1;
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
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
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
            DUTY_PRESSURE => 1.0 + 0.4 * self.conscientiousness,
            _ => 1.0,
        };
        w.max(0.0)
    }

    /// Vorlieben aus der Persönlichkeit (in M1 nur Sparsamkeit: selbst kochen
    /// statt kaufen). Vorlieben-Tags folgen mit der Bewohner-Generierung (1.10).
    pub fn preference(&self, tags: &[String]) -> f32 {
        let mut bonus = 0.0;
        for tag in tags {
            match tag.as_str() {
                "cook" => bonus += PREFERENCE_POINTS * self.thrift,
                "shop" => bonus -= PREFERENCE_POINTS * self.thrift,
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
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location {
    pub place: PlaceId,
}

/// Ortswissen: Wohnung und zuletzt besuchte Orte (der Arbeitsplatz steht in
/// `Role`). Unbekannte Orte werden nicht gefunden.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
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

/// Ein bewerteter Kandidat mit allen Teilscores.
#[derive(Clone, Debug, PartialEq)]
pub struct CandidateScore {
    pub object_id: ObjectId,
    pub object_entity: Entity,
    pub interaction_id: String,
    /// Slot der Interaktion (erster Akteur); Schlüssel der Reservierung.
    pub slot: String,
    pub place: PlaceId,
    pub tier: CandidateTier,
    pub route_ticks: u64,
    pub is_staff: bool,
    pub need_terms: Vec<NeedTerm>,
    /// Beitrag des Pflichtdrucks (nur Pflichtaufgaben der eigenen Rolle).
    pub duty: f32,
    pub route_cost: f32,
    pub plan_penalty: f32,
    /// Bonus für die Hauptaufgabe des Planblocks (Schlaf in der Schlafenszeit).
    pub plan_bonus: f32,
    pub preference: f32,
    pub total: f32,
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
    /// Kein Kandidat mit positivem Score.
    Idle,
}

/// Ein Eintrag im [`DecisionLog`].
#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    pub at: SimTime,
    pub trigger: DecisionTrigger,
    pub block: Option<(BlockKind, BlockHardness)>,
    /// Die besten [`LOG_TOP`] Kandidaten, absteigend nach Score.
    pub candidates: Vec<CandidateScore>,
    /// Anzahl aller bewerteten Kandidaten.
    pub considered: usize,
    /// Index des gewählten Kandidaten in `candidates`.
    pub chosen: Option<usize>,
    /// Zufallswurf in `[0, 1)` der gewichteten Auswahl.
    pub roll: Option<f64>,
    pub outcome: DecisionOutcome,
    pub next_wake: SimTime,
}

impl Decision {
    pub fn chosen_candidate(&self) -> Option<&CandidateScore> {
        self.chosen.and_then(|i| self.candidates.get(i))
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

/// Dringlichkeitskurven aller Bedürfnisse aus der Registry.
#[derive(Resource, Clone, Debug, Default)]
pub struct NeedCurves(pub BTreeMap<String, NeedDef>);

impl NeedCurves {
    pub fn from_registry(registry: &Registry) -> Self {
        Self(registry.needs.clone())
    }
}

/// Alle Viertel-Layouts mit Zuordnung `PlaceId` → Viertel, für Metadaten,
/// Zugang und Wegsuche.
///
/// Orte, die zu keinem Viertel gehören (z. B. in Tests ohne Viertel), gelten
/// als frei zugänglich und sind nur vom selben Ort aus erreichbar.
#[derive(Resource, Clone, Debug, Default)]
pub struct PlaceIndex {
    layouts: BTreeMap<String, DistrictLayout>,
    district_of: BTreeMap<PlaceId, String>,
}

impl PlaceIndex {
    pub fn from_registry(registry: &Registry) -> Self {
        let mut index = Self::default();
        for id in registry.districts().keys() {
            if let Some(layout) = registry.district_layout(id) {
                for &place in layout.place_ids().values() {
                    index.district_of.insert(place, id.clone());
                }
                index.layouts.insert(id.clone(), layout.clone());
            }
        }
        index
    }

    fn layout_of(&self, place: PlaceId) -> Option<&DistrictLayout> {
        self.layouts.get(self.district_of.get(&place)?)
    }

    /// `PlaceId` zu einer stabilen Orts-ID (erstes Viertel, das sie kennt).
    pub fn place_id(&self, key: &str) -> Option<PlaceId> {
        self.layouts.values().find_map(|l| l.place_id(key))
    }

    pub fn meta(&self, place: PlaceId) -> Option<&PlaceMeta> {
        self.layout_of(place)?.place_meta(place)
    }

    /// Zugang nach den Regeln des Viertels; Orte ohne Viertel sind frei.
    pub fn can_enter(&self, place: PlaceId, ctx: &AccessContext) -> bool {
        match self.layout_of(place) {
            Some(layout) => layout.can_enter(place, ctx),
            None => true,
        }
    }

    /// Reisezeit in Ticks oder `None`, wenn `to` von `from` aus nicht
    /// erreichbar ist. Öffnungszeiten unterwegs werden nicht geprüft (nur am
    /// Ziel bei Ankunft, siehe `score_agent`).
    pub fn route_ticks(&self, from: PlaceId, to: PlaceId, ctx: &AccessContext) -> Option<u64> {
        self.route(from, to, ctx).map(|r| r.cost_ticks)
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
        let a = self.district_of.get(&from)?;
        let b = self.district_of.get(&to)?;
        if a != b {
            return None;
        }
        self.layouts[a].find_route(from, to, &static_access(ctx))
    }

    /// Kosten der günstigsten erlaubten Kante `from → to`. Entlang einer
    /// Route aus [`Self::route`] ergibt die Summe genau `Route::cost_ticks`.
    pub fn leg_ticks(&self, from: PlaceId, to: PlaceId, ctx: &AccessContext) -> Option<u64> {
        let layout = self.layout_of(from)?;
        if !layout.can_enter(to, &static_access(ctx)) {
            return None;
        }
        layout
            .graph()
            .neighbors(from)
            .iter()
            .filter(|e| e.to == to)
            .map(|e| e.cost_ticks)
            .min()
    }

    /// Alle Orte, die `select` für die Metadaten liefert, im selben Viertel wie
    /// `place`, aufsteigend nach `PlaceId`.
    fn places_matching(
        &self,
        place: PlaceId,
        select: impl Fn(&PlaceMeta) -> Option<&String>,
    ) -> Vec<PlaceId> {
        let Some(layout) = self.layout_of(place) else {
            return Vec::new();
        };
        let Some(key) = layout.place_meta(place).and_then(&select) else {
            return Vec::new();
        };
        let mut out: Vec<PlaceId> = layout
            .place_ids()
            .values()
            .copied()
            .filter(|&p| layout.place_meta(p).and_then(&select) == Some(key))
            .collect();
        out.sort_unstable();
        out
    }

    /// Alle Orte im selben Gebäude.
    pub fn places_in_building(&self, place: PlaceId) -> Vec<PlaceId> {
        self.places_matching(place, |m| m.building_id.as_ref())
    }

    /// Alle Orte in derselben Einheit (Wohnung, Laden) oder nur `place` selbst.
    pub fn places_in_unit(&self, place: PlaceId) -> Vec<PlaceId> {
        let unit = self.places_matching(place, |m| m.unit_id.as_ref());
        if unit.is_empty() { vec![place] } else { unit }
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
    /// Unterwegs: Die Ankunft verarbeitet `execution::advance_travel`.
    travelling: bool,
    /// Zugangskontext für den Start des gewählten Tasks.
    access: AccessContext,
    /// Spieler wählen selbst (Intents); die Aktionswahl lässt sie unberührt.
    is_player: bool,
    /// Alle gültigen Kandidaten, absteigend nach Score (stabil sortiert).
    candidates: Vec<CandidateScore>,
    block: Option<(BlockKind, BlockHardness)>,
    /// Ende des aktiven Planblocks (nächster Auslöser „Planblock wechselt“).
    block_end: Option<SimTime>,
    /// Kommender Aufbruch zur Schicht (nächster Auslöser „Aufbruch“).
    departure: Option<SimTime>,
    /// Eine belegte Körperpflege der Morgenroutine wird frei (Notiz 0022).
    slot_free_at: Option<SimTime>,
}

/// Was die Bewertung über den Agenten wissen muss.
struct AgentView<'a> {
    id: AgentId,
    now: SimTime,
    needs: Needs,
    personality: Personality,
    location: Option<PlaceId>,
    known: Option<&'a KnownPlaces>,
    role: Option<(&'a Role, &'a RoleDef)>,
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
}

impl AgentView<'_> {
    /// Pflicht-Interaktion der eigenen Rolle (Tag aus `duty_tags`).
    fn is_duty(&self, interaction: &city_content::Interaction) -> bool {
        self.role
            .is_some_and(|(_, def)| interaction.tags.iter().any(|t| def.duty_tags.contains(t)))
    }

    /// Endet etwas erst bei `end`, verpasst der Agent den Aufbruch zur
    /// nächsten Schicht. Ohne bekannten Weg zählt der Schichtbeginn.
    fn must_leave_before(&self, end: SimTime) -> bool {
        self.departure
            .or(self.next_shift)
            .is_some_and(|leave| end > leave)
    }

    /// Personal an `place`: am eigenen Arbeitsplatz (dieselbe Einheit) oder
    /// über die Personalrechte der Rolle.
    fn is_staff(&self, places: &PlaceIndex, place: PlaceId) -> bool {
        let Some((role, def)) = self.role else {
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
}

/// Zugang ohne Öffnungszeiten (für Wege; Öffnungszeiten zählen erst beim Betreten).
fn static_access(ctx: &AccessContext) -> AccessContext {
    AccessContext {
        time: None,
        ..ctx.clone()
    }
}

/// Zugangskontext eines Agenten aus der Welt (ohne Zeit).
pub(crate) fn agent_access(world: &World, entity: Entity) -> AccessContext {
    let role = world.get::<Role>(entity).and_then(|r| {
        world
            .resource::<RoleCatalog>()
            .roles
            .get(&r.role_id)
            .map(|def| (r, def))
    });
    access_context(
        world.resource::<PlaceIndex>(),
        world.resource::<PlaceLocks>(),
        world.get::<KnownPlaces>(entity),
        role,
    )
}

/// Zugangskontext eines Agenten (ohne Zeit): Haushalt aus der Wohnung,
/// Personalrechte aus Arbeitsplatz und Rolle, dynamische Sperren.
fn access_context(
    places: &PlaceIndex,
    locks: &PlaceLocks,
    known: Option<&KnownPlaces>,
    role: Option<(&Role, &RoleDef)>,
) -> AccessContext {
    let mut ctx = AccessContext {
        locked_places: locks.0.clone(),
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
    ctx
}

/// Kandidatenorte in der Reihenfolge der Stufen, ohne Duplikate.
fn candidate_places(places: &PlaceIndex, view: &AgentView) -> Vec<(PlaceId, CandidateTier)> {
    let mut out = Vec::new();
    let Some(here) = view.location else {
        return out;
    };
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
    if let Some(k) = view.known {
        known.extend(k.home);
    }
    if let Some((role, _)) = view.role {
        known.extend(role.workplace);
    }
    if let Some(k) = view.known {
        known.extend(k.permanent.iter().copied());
        known.extend(k.recent.iter().rev());
    }
    for place in known {
        for p in places.places_in_unit(place) {
            push(p, CandidateTier::KnownPlace, &mut out);
        }
    }
    out
}

/// Bewertet alle Kandidaten eines Agenten. Rein lesend und unabhängig von
/// anderen Agenten. Liefert dazu, wann die früheste belegte Körperpflege der
/// Morgenroutine frei wird, die sonst Kandidat wäre (Notiz 0022).
fn score_agent(
    view: &AgentView,
    places: &PlaceIndex,
    objects_by_place: &BTreeMap<PlaceId, Vec<(ObjectId, Entity)>>,
    world: &World,
) -> (Vec<CandidateScore>, Option<SimTime>) {
    let catalog = world.resource::<ObjectCatalog>();
    let curves = world.resource::<NeedCurves>();
    let reservations = world.resource::<Reservations>();
    let rates = world.resource::<NeedRates>();
    let mut out = Vec::new();
    let mut slot_free_at: Option<SimTime> = None;
    let Some(here) = view.location else {
        return (out, slot_free_at);
    };
    for (place, tier) in candidate_places(places, view) {
        let Some(objects) = objects_by_place.get(&place) else {
            continue;
        };
        let Some(route_ticks) = places.route_ticks(here, place, &view.access) else {
            continue; // unerreichbar
        };
        let arrival = view.now + route_ticks;
        let room_accessible = places.can_enter(
            place,
            &AccessContext {
                time: Some(arrival),
                ..view.access.clone()
            },
        );
        if !room_accessible {
            continue; // z. B. bei Ankunft geschlossen
        }
        let is_staff = view.is_staff(places, place);
        let ctx = InteractionContext::npc(room_accessible, is_staff);
        // Weckzeit für Interaktionen mit Wecker an diesem Ort: vor der
        // Schicht (Notiz 0012) oder am Ende der Schlafenszeit (Notiz 0014).
        // Erst berechnet, wenn ein Objekt hier eine solche Interaktion anbietet.
        let mut alarm: Option<Option<SimTime>> = None;
        let mut alarm_here = || {
            *alarm.get_or_insert_with(|| {
                let before_work = view.next_shift.and_then(|shift| {
                    let work = view.role.and_then(|(r, _)| r.workplace)?;
                    let route = places.route_ticks(place, work, &view.access)?;
                    Some(SimTime::from_ticks(
                        shift.ticks().saturating_sub(route + WAKE_BUFFER_TICKS),
                    ))
                });
                [before_work, view.bedtime_end].into_iter().flatten().min()
            })
        };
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
                // Weckreiz (Notiz 0016): Wer ein Bedürfnis schon fast
                // ausgeschöpft hat, wird bald wieder geweckt.
                let need_wake = need_wake_time(interaction, &view.needs, rates, view.now);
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
                    && !view.is_duty(interaction)
                    && view.must_leave_before(
                        view.now + route_ticks + interaction.duration.max_ticks(),
                    )
                {
                    continue;
                }
                let Some(slot) = interaction
                    .actors
                    .first()
                    .and_then(|a| object_def.slot(&a.slot))
                else {
                    continue;
                };
                let check =
                    check_interaction_conditions(interaction, state, &slot.id, slot.binding, ctx);
                // Belegt: Ende der laufenden Interaktion des anderen Agenten.
                // Nur für Körperpflege in der Morgenroutine gebraucht (Notiz
                // 0022); alles andere fällt wie bisher gleich heraus.
                let awaitable = view
                    .block
                    .is_some_and(|(block, _)| block.kind == BlockKind::MorningRoutine)
                    && interaction.tags.iter().any(|t| t == MORNING_TAG);
                let occupied_until = match &check {
                    Err(InteractionError::SlotOccupied { by, .. }) if awaitable => world
                        .resource::<AgentIndex>()
                        .0
                        .get(by)
                        .and_then(|&e| world.get::<ActiveInteraction>(e))
                        .map(|a| a.ends_at + 1)
                        .filter(|&free| free > view.now),
                    _ => None,
                };
                if (check.is_err() && occupied_until.is_none())
                    || reservations
                        .check(&SlotKey::new(object_id, slot.id.clone()), view.id)
                        .is_err()
                {
                    continue; // Vertrag nicht erfüllt oder von anderen reserviert
                }
                let scored = score_interaction(
                    view,
                    curves,
                    interaction,
                    alarm,
                    CandidateScore {
                        object_id,
                        object_entity,
                        interaction_id: interaction.id.clone(),
                        slot: slot.id.clone(),
                        place,
                        tier,
                        route_ticks,
                        is_staff,
                        need_terms: Vec::new(),
                        duty: 0.0,
                        route_cost: 0.0,
                        plan_penalty: 0.0,
                        plan_bonus: 0.0,
                        preference: 0.0,
                        total: 0.0,
                    },
                );
                if let Some(free) = occupied_until {
                    // Morgenroutine (Notiz 0022): Ist die Dusche gerade belegt,
                    // wartet der Agent höchstens, bis sie frei wird.
                    if scored.plan_bonus > 0.0 && scored.total > 0.0 {
                        slot_free_at = Some(slot_free_at.map_or(free, |f| f.min(free)));
                    }
                    continue;
                }
                // Nicht endliche Scores würden `total_cmp` nach vorn sortieren.
                if scored.total.is_finite() && has_occasion(&scored, interaction) {
                    out.push(scored);
                }
            }
        }
    }
    // Absteigend nach Score; Gleichstand nach stabiler ID.
    out.sort_by(|a, b| {
        b.total
            .total_cmp(&a.total)
            .then(a.object_id.cmp(&b.object_id))
            .then_with(|| a.interaction_id.cmp(&b.interaction_id))
    });
    (out, slot_free_at)
}

/// Score-Formel aus dem Projektplan für einen Kandidaten.
fn score_interaction(
    view: &AgentView,
    curves: &NeedCurves,
    interaction: &city_content::Interaction,
    alarm: Option<SimTime>,
    mut c: CandidateScore,
) -> CandidateScore {
    let is_duty = view.is_duty(interaction);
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
    for (need, &advertised) in &interaction.advertises {
        if need == DUTY_PRESSURE {
            if is_duty && c.is_staff {
                let minutes = duty_minutes;
                c.duty = view.personality.need_weight(DUTY_PRESSURE)
                    * duty_urgency(minutes, false)
                    * advertised as f32;
            }
            continue;
        }
        let (Some(curve), Some(&value)) = (curves.0.get(need), view.needs.values.get(need)) else {
            continue; // unbekanntes Bedürfnis (z. B. „travel“) bewertet M1 nicht
        };
        let urgency = curve.urgency_at(value);
        let weight = view.personality.need_weight(need);
        let gain = (advertised as f32).min(100.0 - value).max(0.0);
        // Status-Multiplikator s_b ist in M1 immer 1.
        c.need_terms.push(NeedTerm {
            need: need.clone(),
            value,
            urgency,
            weight,
            gain,
            score: weight * urgency * gain,
        });
    }
    c.route_cost =
        ROUTE_COST_PER_MINUTE * (c.route_ticks as f32 / SimTime::TICKS_PER_MINUTE as f32);
    c.plan_penalty = match view.block {
        Some((block, _))
            if !interaction
                .tags
                .iter()
                .any(|t| block.allowed_tags.contains(t)) =>
        {
            match block.hardness {
                // Der Weg zur Schicht beginnt noch im Block davor.
                _ if is_duty && c.is_staff && leaving_for_shift => 0.0,
                BlockHardness::Hard => PLAN_PENALTY_HARD,
                BlockHardness::Soft => PLAN_PENALTY_SOFT,
                BlockHardness::Open => PLAN_PENALTY_OPEN,
            }
        }
        _ => 0.0,
    };
    // Interaktionen mit Wecker enden rechtzeitig vor der Schicht; sie gelten
    // als Verstoß gegen den harten Arbeitsblock, wenn bis zum Wecken weniger
    // als `MIN_ALARM_WINDOW_TICKS` blieben (Notiz 0012). Alles andere, was
    // über den Aufbruch hinaus liefe, bietet `score_agent` gar nicht erst an
    // (Notiz 0013).
    let too_short =
        alarm.is_some_and(|alarm| view.now + c.route_ticks + MIN_ALARM_WINDOW_TICKS > alarm);
    if !is_duty && too_short {
        c.plan_penalty = c.plan_penalty.max(PLAN_PENALTY_HARD);
    }
    // Schlafenszeit (Notiz 0014): Wer nachts aufwacht, legt sich wieder hin,
    // auch wenn die Energie dafür kaum noch zählt.
    c.plan_bonus = match view.block {
        Some((block, _))
            if block.kind.is_bedtime()
                && block.hardness == BlockHardness::Hard
                && interaction.tags.iter().any(|t| t == SLEEP_TAG) =>
        {
            PLAN_BONUS_BEDTIME
        }
        // Morgenroutine (Notiz 0022): Die tägliche Dusche gehört an den
        // Morgen, auch wenn die Hygiene noch nicht spürbar fehlt.
        Some((block, _))
            if block.kind == BlockKind::MorningRoutine
                && interaction.tags.iter().any(|t| t == MORNING_TAG)
                && primary_terms(&c, interaction).any(|(t, advertised)| {
                    t.gain >= MORNING_MIN_GAIN_SHARE * advertised as f32
                }) =>
        {
            PLAN_BONUS_MORNING
        }
        _ => 0.0,
    };
    c.preference = view.personality.preference(&interaction.tags);
    c.total =
        c.need_terms.iter().map(|t| t.score).sum::<f32>() + c.duty - c.route_cost - c.plan_penalty
            + c.plan_bonus
            + c.preference;
    c
}

/// Anlass (Notiz 0017): Angeboten wird nur, was ein spürbares Hauptbedürfnis
/// bedient (Dringlichkeit mindestens [`MIN_OCCASION_URGENCY`], Hauptbedürfnis
/// nach [`PRIMARY_NEED_SHARE`]). Ausgenommen sind Pflichten, Interaktionen ohne
/// bewertetes Bedürfnis (z. B. Reisen) und Interaktionen mit Planbonus: Schlaf
/// in der Schlafenszeit (Notiz 0014), Körperpflege in der Morgenroutine
/// (Notiz 0022).
fn has_occasion(c: &CandidateScore, interaction: &city_content::Interaction) -> bool {
    if c.duty > 0.0 || c.plan_bonus > 0.0 {
        return true;
    }
    let mut primary = primary_terms(c, interaction).peekable();
    // Kein bewertetes Bedürfnis mit beworbenem Gewinn: kein Anlass nötig.
    if primary.peek().is_none() {
        return true;
    }
    primary.any(|(t, _)| t.urgency >= MIN_OCCASION_URGENCY)
}

/// Bewertete Hauptbedürfnisse eines Kandidaten mit ihrem beworbenen Gewinn:
/// mindestens [`PRIMARY_NEED_SHARE`] des größten beworbenen Gewinns (Notiz
/// 0017).
fn primary_terms<'a>(
    c: &'a CandidateScore,
    interaction: &'a city_content::Interaction,
) -> impl Iterator<Item = (&'a NeedTerm, i32)> + 'a {
    let advertised = |t: &NeedTerm| interaction.advertises.get(&t.need).map_or(0, |&a| a);
    let largest = c.need_terms.iter().map(advertised).max().unwrap_or(0);
    c.need_terms
        .iter()
        .map(move |t| (t, advertised(t)))
        .filter(move |&(_, a)| largest > 0 && a as f32 >= PRIMARY_NEED_SHARE * largest as f32)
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
        is_player: world.get::<PlayerControlled>(entity).is_some(),
        travelling: world
            .get::<CurrentTask>(entity)
            .is_some_and(CurrentTask::is_travelling),
        access: AccessContext::default(),
        candidates: Vec::new(),
        block: block.map(|(b, ..)| (b.kind, b.hardness)),
        block_end: block.map(|(.., end)| end),
        departure: None,
        slot_free_at: None,
    };
    if eval.busy_until.is_some() || eval.is_player || eval.travelling {
        return eval;
    }
    let Some(needs) = world.get::<Needs>(entity) else {
        return eval;
    };
    let role = world.get::<Role>(entity).and_then(|r| {
        world
            .resource::<RoleCatalog>()
            .roles
            .get(&r.role_id)
            .map(|def| (r, def))
    });
    let known = world.get::<KnownPlaces>(entity);
    let access = access_context(places, world.resource::<PlaceLocks>(), known, role);
    let location = world.get::<Location>(entity).map(|l| l.place);
    let next_shift = plans.and_then(|p| p.next_shift_start(now));
    let departure = next_shift
        .zip(role.and_then(|(r, _)| r.workplace))
        .zip(location)
        .and_then(|((shift, work), here)| {
            let route = places.route_ticks(here, work, &access)?;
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
    }
    let view = AgentView {
        id,
        now,
        needs: needs_at(needs, now, world.resource::<NeedRates>(), &NeedGains::new()),
        personality: world
            .get::<Personality>(entity)
            .copied()
            .unwrap_or_default(),
        location,
        known,
        role,
        block: block.map(|(b, start, _)| (b, start)),
        next_shift,
        departure,
        bedtime_end: plans.and_then(|p| p.bedtime_end(now)),
        access,
    };
    (eval.candidates, eval.slot_free_at) = {
        crate::trace_span!("decide_score_candidates");
        score_agent(&view, places, objects, world)
    };
    eval.access = view.access;
    eval.departure = departure.filter(|&d| d > now);
    eval
}

// ---------------------------------------------------------------------------
// Phasen 2 bis 4: Auswahl, Auflösung der Slot-Konflikte, Start
// ---------------------------------------------------------------------------

/// Indizes der Auswahl: höchstens [`TOP_CANDIDATES`] mit positivem Score und
/// mindestens [`MIN_SHARE_OF_BEST`] des besten.
fn selection_pool(candidates: &[CandidateScore]) -> Vec<usize> {
    let Some(best) = candidates.first().map(|c| c.total) else {
        return Vec::new();
    };
    candidates
        .iter()
        .take(TOP_CANDIDATES)
        .enumerate()
        .filter(|(_, c)| c.total > 0.0 && c.total >= MIN_SHARE_OF_BEST * best)
        .map(|(i, _)| i)
        .collect()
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

    // Phase 3: Auflösung der Konflikte um denselben Slot.
    let winners = resolve_claims(now, &picks);

    // Phase 4: Anwenden sequentiell nach AgentId.
    crate::trace_span!("decide_apply");
    for pick in picks {
        let won = winners.contains(&pick.id);
        apply_pick(world, now, pick, won, logging);
    }
}

/// Auswahl eines Agenten, bevor Konflikte aufgelöst sind.
struct Pick {
    id: AgentId,
    entity: Entity,
    access: AccessContext,
    candidates: Vec<CandidateScore>,
    block: Option<(BlockKind, BlockHardness)>,
    block_end: Option<SimTime>,
    departure: Option<SimTime>,
    slot_free_at: Option<SimTime>,
    chosen: Option<usize>,
    roll: Option<f64>,
}

impl Pick {
    fn claim(&self) -> Option<&CandidateScore> {
        self.chosen.map(|i| &self.candidates[i])
    }
}

/// Zählt die Weckung und wählt gewichtet einen Kandidaten. Spieler, Reisende
/// und Beschäftigte wählen nicht (`None`).
fn pick_one(world: &mut World, now: SimTime, eval: Evaluation) -> Option<Pick> {
    let Evaluation {
        id,
        entity,
        busy_until,
        travelling,
        access,
        is_player,
        candidates,
        block,
        block_end,
        departure,
        slot_free_at,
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

    // Spieler: kein Zufallswurf, keine neue Weckung, kein Protokolleintrag.
    // Unterwegs: Die Ankunft verarbeitet `execution::advance_travel`.
    if is_player || travelling {
        return None;
    }

    // Läuft eine Interaktion, weckt ihr Abschluss den Agenten (TaskEnded).
    if let Some(ends_at) = busy_until {
        schedule_wake(world, id, entity, (ends_at + 1).max(now + 1));
        return None;
    }

    let pool = selection_pool(&candidates);
    let (chosen, roll) = if pool.is_empty() {
        (None, None)
    } else {
        let mut rng = world
            .get_mut::<AgentRng>(entity)
            .expect("Agent hat AgentRng");
        let roll = unit_f64(&mut rng.0);
        (Some(weighted_pick(&candidates, &pool, roll)), Some(roll))
    };
    Some(Pick {
        id,
        entity,
        access,
        candidates,
        block,
        block_end,
        departure,
        slot_free_at,
        chosen,
        roll,
    })
}

/// Je Slot gewinnt die früheste geschätzte Ankunft, bei Gleichstand die
/// kleinere `AgentId` (Projektplan „Reservierung und Warteschlangen“).
fn resolve_claims(now: SimTime, picks: &[Pick]) -> BTreeSet<AgentId> {
    let mut best: BTreeMap<SlotKey, (SimTime, AgentId)> = BTreeMap::new();
    for pick in picks {
        let Some(c) = pick.claim() else {
            continue;
        };
        let bid = (now + c.route_ticks, pick.id);
        best.entry(SlotKey::new(c.object_id, c.slot.clone()))
            .and_modify(|b| *b = (*b).min(bid))
            .or_insert(bid);
    }
    best.into_values().map(|(_, id)| id).collect()
}

fn apply_pick(world: &mut World, now: SimTime, pick: Pick, won: bool, logging: bool) {
    let Pick {
        id,
        entity,
        access,
        candidates,
        block,
        block_end,
        departure,
        slot_free_at,
        chosen,
        roll,
    } = pick;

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

    // `begin_task` plant die nächste Weckung selbst; sonst geschieht es hier.
    let mut began = false;
    let (outcome, next_wake, next_trigger) = match chosen.map(|i| &candidates[i]) {
        None => {
            drop_task(world, id, entity);
            let mut rng = world
                .get_mut::<AgentRng>(entity)
                .expect("Agent hat AgentRng");
            let wait = random_minutes(&mut rng.0, IDLE_MINUTES) * SimTime::TICKS_PER_MINUTE;
            // Wird die belegte Dusche der Morgenroutine früher frei, wacht der
            // Agent dann auf (Notiz 0022).
            let next = until_block_end(slot_free_at.map_or(now + wait, |f| f.min(now + wait)));
            (
                DecisionOutcome::Idle,
                next,
                trigger_for(next, DecisionTrigger::IdleTimeout),
            )
        }
        Some(_) if !won => {
            // Verloren: im Folgetick neu wählen; der Slot ist dann reserviert
            // oder belegt und fällt aus der Bewertung.
            drop_task(world, id, entity);
            (
                DecisionOutcome::SlotTaken,
                now + 1,
                DecisionTrigger::SlotTaken,
            )
        }
        Some(c) => {
            began = true;
            let choice = TaskChoice {
                object_id: c.object_id,
                object_entity: c.object_entity,
                interaction_id: c.interaction_id.clone(),
                slot: c.slot.clone(),
                place: c.place,
                is_staff: c.is_staff,
            };
            match begin_task(world, id, entity, choice, &access) {
                BeginOutcome::Interacting { ends_at } => (
                    DecisionOutcome::Started { ends_at },
                    (ends_at + 1).max(now + 1),
                    DecisionTrigger::TaskEnded,
                ),
                BeginOutcome::Travelling {
                    leg_arrival,
                    arrival,
                } => (
                    DecisionOutcome::Travelling { arrival },
                    leg_arrival,
                    DecisionTrigger::TaskEnded,
                ),
                BeginOutcome::SlotTaken => (
                    DecisionOutcome::SlotTaken,
                    now + 1,
                    DecisionTrigger::SlotTaken,
                ),
                BeginOutcome::Unreachable => (
                    DecisionOutcome::Unreachable,
                    now + 1,
                    DecisionTrigger::TaskAborted,
                ),
            }
        }
    };

    if !began {
        schedule_wake(world, id, entity, next_wake);
    }

    if let Some(mut log) = world.get_mut::<DecisionLog>(entity) {
        let trigger = std::mem::replace(&mut log.next_trigger, next_trigger);
        if logging {
            let considered = candidates.len();
            let mut top = candidates;
            top.truncate(LOG_TOP);
            log.push(Decision {
                at: now,
                trigger,
                block,
                candidates: top,
                considered,
                chosen,
                roll,
                outcome,
                next_wake,
            });
        }
    }
}

#[cfg(test)]
mod tests;
