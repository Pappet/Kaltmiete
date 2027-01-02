//! Smart Objects, Slot-Belegung und Auswertung von Ein-Schritt-Interaktionen
//! (Umsetzungsplan M1, Aufgabe 1.3; Projektplan „Smart Objects und Interaktionsvertrag“).
//!
//! Der Vertrag gilt identisch für NPCs und den Spieler (Leitprinzip 2).

use crate::business::substitute::current_role;
use crate::components::{Agent, Needs};
use crate::day_plan::{BlockHardness, BlockKind, DayPlans};
use crate::determinism::StateHasher;
use crate::goods::{
    self, ActorGoods, GoodsCatalog, GoodsError, GoodsRules, ItemClaims, ObjectGoods,
};
use crate::household::EligibilityRules;
use crate::joint::{JointKey, JointMember, Joints};
use crate::needs::{NeedGains, NeedRates, advance_needs, agent_rates, needs_at};
use crate::reservations::{Reservations, SlotKey};
use crate::scheduler::{AgentIndex, AgentRng};
use crate::tasks::{ActorSide, actor_of, slot_free_for};
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_content::{ExecutionMode, Interaction, ObjectType, Registry, SlotBinding, StateValue};
use city_core::rules::{CollectScope, Condition, Effect};
use city_core::{AgentId, ItemId, Money, ObjectId, PlaceId, SimTime};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::Rng;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

/// Katalog aller Objekttypen und Interaktionen aus der `Registry`.
#[derive(Resource, Clone, Debug, Default)]
pub struct ObjectCatalog {
    pub objects: BTreeMap<String, ObjectType>,
    pub interactions: BTreeMap<String, Interaction>,
}

impl ObjectCatalog {
    pub fn from_registry(registry: &Registry) -> Self {
        Self {
            objects: registry.objects.clone(),
            interactions: registry.interactions.clone(),
        }
    }
}

/// Zuordnung stabile `ObjectId` → Entity (verhindert doppelte IDs und
/// garantiert deterministische Sortierung analog zu `AgentIndex`).
///
/// Invariante: Objekte nur über [`crate::SimWorld::spawn_object`] anlegen,
/// das auch den internen Index „Objekte nach Ort“ pflegt. Ein Eintrag hier
/// darf nicht entfernt werden, solange die Entity noch ein `SmartObject`
/// trägt; sonst bietet die Aktionswahl das Objekt weiter an.
#[derive(Resource, Debug, Default)]
pub struct ObjectIndex(pub BTreeMap<ObjectId, Entity>);

/// Objekte nach Ort, je Ort aufsteigend nach `ObjectId`. Für die
/// Kandidatensuche der Aktionswahl (`ai::score_agent`).
///
/// Wird in [`crate::SimWorld::spawn_object`] zusammen mit [`ObjectIndex`]
/// gepflegt, statt in jedem Tick über alle Objekte der Welt neu aufgebaut zu
/// werden (Profil in `docs/perf/m1.md`, Issue #42). Objekte wechseln ihren
/// Ort nie. Kein Teil des Hashes.
///
/// Invariante: Der Index enthält dieselben Objekte wie [`ObjectIndex`],
/// soweit ihre Entities noch ein `SmartObject` tragen. Einträge von
/// despawnten Objekten dürfen stehen bleiben; die Bewertung überspringt
/// Entities ohne `SmartObject`. Deshalb nur crate-intern und nur über
/// `spawn_object` beschrieben; einen Pfad, der Objekte entfernt, gibt es
/// derzeit nicht. Kommt einer hinzu, muss er beide Indizes pflegen.
#[derive(Resource, Debug, Default)]
pub(crate) struct ObjectsByPlace(pub(crate) BTreeMap<PlaceId, Vec<(ObjectId, Entity)>>);

impl ObjectsByPlace {
    /// Trägt ein Objekt ein und hält die Reihenfolge nach `ObjectId`.
    pub(crate) fn insert(&mut self, place: PlaceId, id: ObjectId, entity: Entity) {
        let objects = self.0.entry(place).or_default();
        let at = objects.partition_point(|&(other, _)| other < id);
        objects.insert(at, (id, entity));
    }
}

/// Endzeiten aller laufenden Interaktionen, damit `SimWorld::next_event_tick(&self)`
/// den nächsten Abschluss-Tick ohne `&mut self` bestimmen kann.
#[derive(Resource, Debug, Default)]
pub struct InteractionSchedule {
    active_ends: BTreeMap<AgentId, SimTime>,
    /// Abgeleitet aus `active_ends`: nach Zeit geordnet. [`Self::next_end`]
    /// läuft in jedem Schritt.
    by_end: BTreeSet<(SimTime, AgentId)>,
}

impl InteractionSchedule {
    pub fn record(&mut self, agent: AgentId, ends_at: SimTime) {
        if let Some(old) = self.active_ends.insert(agent, ends_at) {
            self.by_end.remove(&(old, agent));
        }
        self.by_end.insert((ends_at, agent));
    }

    pub fn remove(&mut self, agent: AgentId) {
        if let Some(end) = self.active_ends.remove(&agent) {
            self.by_end.remove(&(end, agent));
        }
    }

    /// Frühester Abschlusszeitpunkt einer laufenden Interaktion.
    pub fn next_end(&self) -> Option<SimTime> {
        self.by_end.first().map(|&(end, _)| end)
    }
}

/// Instanz eines Smart Objects in der Simulationswelt.
#[derive(Component, Clone, Debug)]
pub struct SmartObject {
    pub id: ObjectId,
    pub type_id: String,
    pub place: PlaceId,
}

/// Tausendstel Zustandspunkte: 100 Punkte = 100 000 (Issue #54). Festkomma
/// statt `f32`, damit Verschleiß aus Bruchteilen (0,05 je Tag) ohne Rundung
/// im Hash und über Tausende Nutzungen exakt bleibt.
pub const CONDITION_SCALE: u32 = 1_000;
/// Voller Zustand (100 Punkte) in Tausendsteln.
pub const CONDITION_MAX_MILLI: u32 = 100 * CONDITION_SCALE;

/// Startzustand eines platzierten Objekts (Content, Issue #54).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ObjectStart {
    /// 0–100; `None` = 100.
    pub condition: Option<u8>,
    /// `Some(_)` setzt das Flag `broken`; `None` = Zustand des Typs.
    pub broken: Option<bool>,
}

/// Dynamischer Zustand eines Smart Objects (Flags, Zustandswert, belegte Slots).
#[derive(Component, Clone, Debug, Default)]
pub struct ObjectState {
    pub values: BTreeMap<String, StateValue>,
    pub occupied_slots: BTreeMap<String, AgentId>,
    /// Zustand in Tausendsteln (0..=100 000, Issue #54).
    pub condition_milli: u32,
    /// Eigener Zufall des Objekts für Ausfallwürfe (Issue #54). `Some` genau
    /// dann, wenn der Typ ausfallen kann (`WearSpec::can_fail`) und der Ort
    /// ein Eigentümerkonto hat (`OwnerDirectory`, O19); sonst wird nie
    /// gewürfelt. Seed aus [`crate::determinism::object_rng`]; im Hash über
    /// die Wortposition.
    pub wear_rng: Option<ChaCha8Rng>,
}

impl ObjectState {
    /// Zustand des Typs mit vollem Zustand und ohne eigenen Zufall
    /// (Testaufbauten, Altaufrufer).
    pub fn from_type(def: &ObjectType) -> Self {
        Self::new(def, ObjectStart::default(), None)
    }

    /// Startzustand: Zustand des Typs, dann `condition`/`broken` aus Viertel
    /// bzw. Szenario, dann der eigene Zufall.
    pub fn new(def: &ObjectType, start: ObjectStart, rng: Option<ChaCha8Rng>) -> Self {
        let mut state = Self {
            values: def.state.clone(),
            occupied_slots: BTreeMap::new(),
            condition_milli: u32::from(start.condition.unwrap_or(100).min(100)) * CONDITION_SCALE,
            wear_rng: rng,
        };
        if let Some(broken) = start.broken {
            state.set_flag("broken", broken);
        }
        state
    }

    /// Ganzzahliger Zustand 0–100 (abgerundet) für Inhalte und Report.
    pub fn condition(&self) -> u8 {
        (self.condition_milli.min(CONDITION_MAX_MILLI) / CONDITION_SCALE) as u8
    }

    pub fn flag(&self, key: &str) -> bool {
        matches!(self.values.get(key), Some(StateValue::Bool(true)))
    }

    pub fn set_flag(&mut self, key: impl Into<String>, value: bool) {
        self.values.insert(key.into(), StateValue::Bool(value));
    }

    pub fn is_slot_free(&self, slot: &str) -> bool {
        !self.occupied_slots.contains_key(slot)
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(u64::from(self.condition_milli));
        h.write_u64(self.values.len() as u64);
        for (k, v) in &self.values {
            h.write_str(k);
            match v {
                StateValue::Bool(b) => {
                    h.write_u64(1);
                    h.write_u64(u64::from(*b));
                }
                StateValue::Int(i) => {
                    h.write_u64(2);
                    h.write_u64(*i as u64);
                }
                StateValue::Float(f) => {
                    h.write_u64(3);
                    h.write_f32(*f);
                }
                StateValue::Text(s) => {
                    h.write_u64(4);
                    h.write_str(s);
                }
            }
        }
        h.write_u64(self.occupied_slots.len() as u64);
        for (slot, agent) in &self.occupied_slots {
            h.write_str(slot);
            h.write_u64(u64::from(agent.raw()));
        }
        // Objekt-RNG (Issue #54): 0 ohne, sonst 1 und die Wortposition.
        match &self.wear_rng {
            None => h.write_u64(0),
            Some(rng) => {
                h.write_u64(1);
                h.write(&rng.get_word_pos().to_le_bytes());
            }
        }
    }
}

/// Laufende Ein-Schritt-Interaktion eines Agenten.
#[derive(Component, Clone, Debug, Serialize, Deserialize)]
pub struct ActiveInteraction {
    /// [`ObjectId::NONE`] bei einem losen oder getragenen Gegenstand (Issue
    /// #79); lesen über [`Self::object`].
    pub object_id: ObjectId,
    /// Nicht im Speicherstand: Das Laden bestimmt sie aus `object_id`.
    #[serde(skip, default = "crate::save::unlinked")]
    pub object_entity: Entity,
    pub interaction_id: String,
    pub slot: String,
    /// Gegenstand, auf den die Interaktion wirkt.
    pub item: Option<ItemId>,
    pub started_at: SimTime,
    pub ends_at: SimTime,
    /// Qualität einer aktiven Ausführung in Promille (`CompleteInteraction`);
    /// ohne sie wird bei Bedarf gezogen.
    pub quality: Option<u16>,
}

impl ActiveInteraction {
    /// Objekt der Interaktion; `None` bei einem losen oder getragenen
    /// Gegenstand.
    pub fn object(&self) -> Option<ObjectId> {
        (self.object_id != ObjectId::NONE).then_some(self.object_id)
    }
}

/// Kontext eines Akteurs für die Vertragsprüfung beim Start einer Interaktion.
///
/// Hinweis: Die automatische Ableitung von `is_staff` aus `Role` und Arbeitsort
/// erfolgt ab #8/#10; der Vertrag prüft `SlotBinding` bereits hier verbindlich.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InteractionContext {
    pub mode: ExecutionMode,
    pub room_accessible: bool,
    pub is_staff: bool,
    /// Ist der Raum jetzt auch ohne Personalrechte offen ([`crate::ai::customer_admits`])?
    /// Kunden-Slots gelten für Personal nur zur Kundenzeit (Notiz 0030). Wer schon in der
    /// Schlange steht oder am Ziel ist, hat es bei der Wahl geprüft und wird noch bedient.
    pub customer_admitted: bool,
    /// Kommt aus einem `Queue`-Schritt (Durchgangsrecht, Issue #48): Die
    /// Prüfung „Vordrängeln“ ([`InteractionError::QueueAhead`]) entfällt.
    pub from_queue: bool,
}

impl InteractionContext {
    pub const fn npc(room_accessible: bool, is_staff: bool) -> Self {
        Self {
            mode: ExecutionMode::Npc,
            room_accessible,
            is_staff,
            customer_admitted: true,
            from_queue: false,
        }
    }
}

/// Grund, warum eine Interaktion nicht gestartet werden darf.
#[derive(Clone, Debug, Error, PartialEq)]
pub enum InteractionError {
    #[error("Objekt {0} existiert bereits")]
    DuplicateObjectId(ObjectId),
    #[error("Objekt-ID {0} ist reserviert")]
    ReservedObjectId(ObjectId),
    #[error("unbekannter Objekttyp `{0}`")]
    UnknownObjectType(String),
    #[error("unbekannte Interaktion `{0}`")]
    UnknownInteraction(String),
    #[error("Objekttyp `{object_type}` bietet Interaktion `{interaction}` nicht an")]
    InteractionNotOffered {
        object_type: String,
        interaction: String,
    },
    #[error("Slot `{slot}` existiert nicht an Objekttyp `{object_type}`")]
    MissingSlot { object_type: String, slot: String },
    #[error("Ausführungsmodus {mode:?} ist für Interaktion `{interaction}` nicht erlaubt")]
    ModeNotAllowed {
        interaction: String,
        mode: ExecutionMode,
    },
    #[error("Slot `{slot}` erfordert Bindung {binding:?}")]
    SlotBindingMismatch { slot: String, binding: SlotBinding },
    #[error("Raum des Objekts ist nicht zugänglich")]
    RoomInaccessible,
    #[error("Slot `{slot}` ist bereits von {by} belegt")]
    SlotOccupied { slot: String, by: AgentId },
    #[error("Slot `{slot}` ist von {by} reserviert")]
    SlotReserved { slot: String, by: AgentId },
    #[error("Gegenstand {item} ist von {by} reserviert")]
    ItemReserved { item: ItemId, by: AgentId },
    #[error("{}", condition_text(.0))]
    ConditionFailed(Condition),
    #[error("Agent {0} führt bereits eine Interaktion aus")]
    AgentBusy(AgentId),
    #[error("Agent-Entity nicht gefunden")]
    AgentNotFound,
    #[error("Objekt-Entity nicht gefunden")]
    ObjectNotFound,
    /// Vor der Kundenseite einer Mehrpersonen-Interaktion steht eine nicht
    /// leere Warteschlange (Vordrängeln, Issue #48).
    #[error("Vor dem Objekt steht die Warteschlange {queue}")]
    QueueAhead { queue: ObjectId },
    /// Der Waren-Plan geht nicht auf (Issue #49): nichts vorrätig, nichts zu
    /// bezahlen, keine eigene Ware, kein Betrieb.
    #[error("Ware: {0}")]
    Goods(GoodsError),
    /// Das Objekt steht nicht im Raum des Spielers (Notiz 0050).
    #[error("Das Objekt ist nicht in diesem Raum")]
    OutOfReach,
    /// Hier hat er keine Stelle oder schon eine (Notiz 0063).
    #[error("Es geht um keine Stelle, die er hier haben oder kündigen kann")]
    NoSuchJob,
    /// Nach einer Kündigung nimmt der Betrieb ihn eine Weile nicht wieder.
    #[error("Der Betrieb stellt ihn erst ab {until} wieder ein")]
    NotHiring { until: SimTime },
    /// Der Gelegenheitsjob hängt nicht aus oder ist nicht seiner (Notiz 0064).
    #[error("Diesen Gelegenheitsjob hat er nicht und kann ihn gerade nicht bekommen")]
    NoGig,
    /// Hier ist keine Wohnung zu mieten, oder es liegt nichts von ihm da (Notiz 0070).
    #[error("Hier ist keine Wohnung frei und nichts eingelagert")]
    NoLodging,
    /// Der Makler hat kein Angebot für ihn (Notiz 0093).
    #[error("Der Makler hat gerade kein Haus für ihn")]
    NotForSale,
    /// So viel muss dafür in der Kasse liegen (Notiz 0070).
    #[error("Dafür braucht er {needed}")]
    TooExpensive { needed: Money },
}

/// Zustandsflag eines Pfandautomaten ohne freies Volumen (Issue #79).
pub(crate) const FULL_FLAG: &str = "full";

/// Lesbarer Grund für die Sperren, die im Spiel vorkommen. Ein voller Automat
/// heißt wie [`GoodsError::MachineFull`], ob das Flag schon steht oder nur das
/// getragene Stück nicht mehr passt.
fn condition_text(condition: &Condition) -> String {
    match condition {
        Condition::NotObjectFlag(flag) if flag == FULL_FLAG => GoodsError::MachineFull.to_string(),
        Condition::NotObjectFlag(flag) if flag == crate::household::BROKEN_FLAG => {
            "Kaputt".to_owned()
        }
        other => format!("Bedingung nicht erfüllt: {other:?}"),
    }
}

/// Prüft die Vertragsbedingungen einer Interaktion: Ausführungsmodus,
/// Raumzugang, Slot-Bindung, freier Slot, Objekt-Flags, Geld- und
/// Warenbedingungen und den Waren-Plan (Issue #49). `actor` ist die Sicht
/// auf Kasse und Tasche des Akteurs, `object` die auf Betrieb und Bestand
/// des Objekts.
#[allow(clippy::too_many_arguments)]
pub fn check_interaction_conditions(
    interaction: &Interaction,
    state: &ObjectState,
    slot: &str,
    slot_binding: SlotBinding,
    ctx: InteractionContext,
    actor: &ActorGoods<'_>,
    object: &ObjectGoods<'_>,
    goods: ContractRules<'_>,
) -> Result<(), InteractionError> {
    check_contract(
        interaction,
        state,
        slot,
        slot_binding,
        ctx,
        actor,
        object,
        goods,
        true,
    )
}

/// Was der Vertrag aus dem Content braucht: Warenkatalog, Warenregeln und
/// Schwellen (Tafel, Issue #52). Aufrufer in der Welt lesen sie mit
/// `tasks::goods_rules`.
pub type ContractRules<'a> = (&'a GoodsCatalog, &'a GoodsRules, &'a EligibilityRules);

/// [`check_interaction_conditions`]; mit `occupancy == false` ohne die
/// Prüfung des freien Slots (zulässige Objekte hinter einer Warteschlange,
/// Issue #48).
///
/// Waren (Issue #49, Entwurf 3.2): `InventoryHasTag`, `MoneyCoversGoods` und
/// der Waren-Plan ([`goods::plan_effects`]) gelten wie `MoneyAtLeast` nur
/// für das zahlende Mitglied ([`pays_once`]); für den Partner einer
/// Mehrpersonen-Interaktion (Personal an der Kasse) sind sie erfüllt.
#[allow(clippy::too_many_arguments)]
pub(crate) fn check_contract(
    interaction: &Interaction,
    state: &ObjectState,
    slot: &str,
    slot_binding: SlotBinding,
    ctx: InteractionContext,
    actor: &ActorGoods<'_>,
    object: &ObjectGoods<'_>,
    (catalog, _rules, eligibility): ContractRules<'_>,
    occupancy: bool,
) -> Result<(), InteractionError> {
    if !interaction.modes.contains(&ctx.mode) {
        return Err(InteractionError::ModeNotAllowed {
            interaction: interaction.id.clone(),
            mode: ctx.mode,
        });
    }
    // Vor einem Kunden-Slot ist auch Personal nur Kundschaft (Notiz 0030).
    if !ctx.room_accessible || (slot_binding == SlotBinding::Customer && !ctx.customer_admitted) {
        return Err(InteractionError::RoomInaccessible);
    }
    if slot_binding == SlotBinding::Staff && !ctx.is_staff {
        return Err(InteractionError::SlotBindingMismatch {
            slot: slot.to_owned(),
            binding: slot_binding,
        });
    }
    if let Some(&occupant) = state.occupied_slots.get(slot).filter(|_| occupancy) {
        return Err(InteractionError::SlotOccupied {
            slot: slot.to_owned(),
            by: occupant,
        });
    }
    // Nur das zahlende Mitglied (Issue #48): Bei mehreren Akteuren zahlt
    // und trägt allein der Slot des ersten (`TransferMoney`, Waren).
    let pay = pays_once(interaction, slot);
    for cond in &interaction.conditions {
        match cond {
            Condition::ObjectFlag(flag) => {
                if !state.flag(flag) {
                    return Err(InteractionError::ConditionFailed(cond.clone()));
                }
            }
            Condition::NotObjectFlag(flag) => {
                if state.flag(flag) {
                    return Err(InteractionError::ConditionFailed(cond.clone()));
                }
            }
            // Beauftragter Handwerker oder Eigentümer (Issue #54, Entwurf 1.7).
            Condition::MayModify => {
                if !actor.rights.may_modify(object.object) {
                    return Err(InteractionError::ConditionFailed(cond.clone()));
                }
            }
            Condition::MoneyAtLeast(_)
            | Condition::InventoryHasTag(_)
            | Condition::MoneyCoversGoods
            | Condition::FoodBankEligible
            | Condition::CarryFree { .. }
            | Condition::HasStatus(_)
            | Condition::Housed(_)
                if !pay => {}
            Condition::MoneyAtLeast(min) => {
                if !crate::economy::money_condition_met(*min, actor.balance) {
                    return Err(InteractionError::ConditionFailed(cond.clone()));
                }
            }
            Condition::InventoryHasTag(tag) => {
                if !goods::inventory_has_tag(actor, object, tag, catalog) {
                    return Err(InteractionError::ConditionFailed(cond.clone()));
                }
            }
            Condition::MoneyCoversGoods => {
                let price = goods::unpaid_price(actor, object, catalog);
                if !crate::economy::money_condition_met(price, actor.balance) {
                    return Err(InteractionError::ConditionFailed(cond.clone()));
                }
            }
            // Status-Effekte (Issue #57).
            Condition::HasStatus(status) => {
                if !actor.statuses.contains(status) {
                    return Err(InteractionError::ConditionFailed(cond.clone()));
                }
            }
            // Tafel (Issue #52, Entwurf 1.5): Kasse unter der Schwelle je
            // Mitglied mal Mitglieder; ohne Haushalt nie.
            Condition::FoodBankEligible => {
                if actor.household.is_none()
                    || !eligibility.food_bank_eligible(actor.balance, actor.members)
                {
                    return Err(InteractionError::ConditionFailed(cond.clone()));
                }
            }
            Condition::Housed(housed) => {
                if actor.housed != Some(*housed) {
                    return Err(InteractionError::ConditionFailed(cond.clone()));
                }
            }
            // Platz für `volume` (Issue #79). Den Zielgegenstand (`volume` 0,
            // `ItemOwner`) kennt nur `item_actions`; die Ladeprüfung lässt
            // beides an Objekten nicht zu.
            Condition::CarryFree { volume } => {
                if *volume == 0
                    || !goods::carry::volume_free(actor.held, *volume, actor.capacity, catalog)
                {
                    return Err(InteractionError::ConditionFailed(cond.clone()));
                }
            }
            Condition::ItemOwner(_) => {
                return Err(InteractionError::ConditionFailed(cond.clone()));
            }
        }
    }
    // Gelegenheitsjobs (Notiz 0064): nur für den Spieler, und nur, was gerade seiner ist.
    if !city_content::gig_steps(interaction).all(|step| actor.rights.gigs.allows(step)) {
        return Err(InteractionError::NoGig);
    }
    // Nach einer Räumung (Notiz 0070): ebenso.
    if !city_content::lodging_steps(interaction).all(|step| actor.rights.lodging.allows(step)) {
        return Err(InteractionError::NoLodging);
    }
    // Verfügbarkeit, „nichts zu essen da“, „kein Betrieb“: dieselbe Rechnung
    // wie beim Abschluss.
    // Herstellung (Issue #51): Bei vollem Bestand ist Backen nicht startbar
    // (`StockFull`).
    if pay && goods::has_goods_effects(interaction) {
        let plan = goods::plan_effects(interaction, actor, object, catalog)
            .map_err(InteractionError::Goods)?;
        goods::production_blocked(interaction, object, &plan).map_err(InteractionError::Goods)?;
    }
    Ok(())
}

/// Wirken Welt- und Geldeffekte (und gilt `MoneyAtLeast`) für den Akteur im
/// Slot `slot`? Bei mehreren Akteuren genau einmal, beim Slot des ersten
/// Akteurs der Liste (Issue #48); bei einem Akteur immer.
pub(crate) fn pays_once(interaction: &Interaction, slot: &str) -> bool {
    interaction
        .actors
        .first()
        .is_none_or(|first| interaction.actors.len() <= 1 || first.slot == slot)
}

/// Zieht eine deterministische Dauer in Ticks innerhalb `[min, max]` aus dem
/// persistenten Zufallsgenerator des Agenten (`AgentRng`).
pub fn draw_duration_ticks(rng: &mut ChaCha8Rng, interaction: &Interaction) -> u64 {
    let min = interaction.duration.min_ticks();
    let max = interaction.duration.max_ticks();
    if min >= max {
        return min;
    }
    let span = max - min + 1;
    min + (rng.next_u64() % span)
}

/// Kontinuierliche Effekte (`ChangeNeedOverTime`) einer Interaktion als
/// Änderungsraten pro Spielstunde.
pub fn over_time_gains(interaction: &Interaction) -> NeedGains {
    let mut gains = NeedGains::new();
    for effect in &interaction.effects {
        if let Effect::ChangeNeedOverTime(need_id, rate_per_hour) = effect {
            *gains.entry(need_id.clone()).or_insert(0.0) += rate_per_hour;
        }
    }
    gains
}

/// Der Eintrag für `need` aus [`over_time_gains`], 0 ohne einen; ohne die übrigen
/// anzulegen.
pub(crate) fn over_time_gain(interaction: &Interaction, need: &str) -> f32 {
    let mut gain = 0.0;
    for effect in &interaction.effects {
        if let Effect::ChangeNeedOverTime(id, rate_per_hour) = effect
            && id == need
        {
            gain += rate_per_hour;
        }
    }
    gain
}

/// Laufende Bedürfnis-Gewinne eines Agenten (leer, wenn er nichts tut oder die
/// Interaktion nicht mehr im Katalog steht).
pub fn active_gains(catalog: &ObjectCatalog, active: Option<&ActiveInteraction>) -> NeedGains {
    active
        .and_then(|a| catalog.interactions.get(&a.interaction_id))
        .map(over_time_gains)
        .unwrap_or_default()
}

/// Zielzustand von `SetCondition` in Tausendsteln (Issue #54, Entwurf 3.6):
/// mit Qualität `min · 1000 + (max − min) · q`, sonst `max · 1000`; Grenzen
/// auf 0–100 Punkte gekappt.
fn condition_from_quality(min: u8, max: u8, by_quality: bool, quality: Option<u16>) -> u32 {
    let max = u32::from(max.min(100));
    let min = u32::from(min).min(max);
    match quality {
        Some(q) if by_quality => min * CONDITION_SCALE + (max - min) * u32::from(q.min(1000)),
        _ => max * CONDITION_SCALE,
    }
}

/// Der auswärtige Betrieb repariert `object` (Issue #221): Flags und Zustand
/// aus den Effekten der Reparatur im Content (`Tag repair`), mit mittlerer
/// Qualität. Ohne Agenten, also ohne dessen Bedürfnisse und Ware. Liefert den
/// Zustand in Punkten; `None` ohne Objekt oder Reparatur.
pub(crate) fn repair_from_outside(world: &mut World, object: ObjectId) -> Option<u8> {
    let entity = *world.resource::<ObjectIndex>().0.get(&object)?;
    let type_id = &world.get::<SmartObject>(entity)?.type_id;
    let catalog = world.resource::<ObjectCatalog>();
    let interactions = &catalog.objects.get(type_id)?.interactions;
    let effects = interactions
        .iter()
        .filter_map(|id| catalog.interactions.get(id))
        .find(|i| i.tags.iter().any(|t| t == "repair"))?
        .effects
        .clone();
    let mut state = world.get_mut::<ObjectState>(entity)?;
    for effect in effects {
        match effect {
            Effect::SetFlag(flag, value) => state.set_flag(flag, value),
            Effect::SetCondition {
                min,
                max,
                by_quality,
            } => state.condition_milli = condition_from_quality(min, max, by_quality, Some(500)),
            _ => {}
        }
    }
    Some(state.condition())
}

/// Wendet Abschlusseffekte einer Interaktion genau einmal an.
///
/// Agenten-Effekte (`ChangeNeed`) wirken auch dann, wenn das Objekt inzwischen
/// entfernt wurde (`state == None`). `quality` ist die Ausführungsqualität in
/// Promille (0..=1000), gezogen nur für `SetCondition { by_quality: true }`
/// (Issue #54); mit `by_quality` und `Some(q)` setzt `SetCondition` den
/// Zustand auf `min + (max − min) · q / 1000` (in Tausendsteln), sonst auf
/// `max`.
pub fn apply_completion_effects(
    interaction: &Interaction,
    needs: &mut Needs,
    state: Option<&mut ObjectState>,
    quality: Option<u16>,
) {
    let mut state = state;
    for effect in &interaction.effects {
        match effect {
            Effect::ChangeNeed(need_id, delta) => {
                let entry = needs.values.entry(need_id.clone()).or_insert(0.0);
                *entry = (*entry + *delta as f32).clamp(0.0, 100.0);
            }
            Effect::SetFlag(flag, value) => {
                if let Some(obj_state) = state.as_deref_mut() {
                    obj_state.set_flag(flag.clone(), *value);
                }
            }
            Effect::SetCondition {
                min,
                max,
                by_quality,
            } => {
                if let Some(obj_state) = state.as_deref_mut() {
                    obj_state.condition_milli =
                        condition_from_quality(*min, *max, *by_quality, quality);
                }
            }
            Effect::ChangeNeedOverTime(_, _) | Effect::ConsumeTag(_) => {}
            // Waren-Effekte wirken mit dem Warenzustand (Issue #49).
            Effect::TakeGoods(_)
            | Effect::PayForGoods
            | Effect::StoreGoods(_)
            | Effect::TakeOwnGoods(_)
            | Effect::TakeGoodsForPantry { .. }
            | Effect::ReceiveGoods { .. }
            | Effect::PickUpItem
            | Effect::PutDownItem { .. }
            | Effect::StowItem
            | Effect::PutItemInto
            | Effect::ConsumeItem
            | Effect::ReturnDeposit
            | Effect::CollectDeposit { .. } => {}
            // Herstellung (Issue #51): wirkt im Abschluss über den
            // Waren-Plan (`settle_goods_and_money`), nicht hier.
            Effect::ProduceGoods { .. } => {}
            // Bucht `economy::apply_money_effects` über das Kontenbuch.
            Effect::TransferMoney { .. } => {}
            // Status-Effekte (Issue #57): setzt `advance_interactions`.
            Effect::SetStatus { .. } => {}
            // Mit der Welt, nur für den Spieler (`player::job`).
            Effect::ApplyForJob | Effect::QuitJob => {}
            // Kisten wandern mit dem Waren-Plan, das Übrige macht `player::gig`.
            Effect::Gig(_) => {}
            // Geld, Vertrag und Ware bucht `player::lodging`.
            Effect::Lodging(_) => {}
            // Ebenso `player::estate`.
            Effect::Estate(_) => {}
        }
    }
}

/// Verarbeitet laufende Interaktionen in `SimSet::Execute` in fester `AgentId`-Reihenfolge.
///
/// Während einer Interaktion passiert nichts: Die Bedürfnisse werden analytisch
/// fortgeschrieben (`needs`). Bei `now >= ends_at` werden die Bedürfnisse mit
/// den `ChangeNeedOverTime`-Gewinnen bis `ends_at` fortgeschrieben, danach die
/// Abschlusseffekte genau einmal angewendet, der Slot freigegeben und
/// `ActiveInteraction` immer bereinigt (auch wenn Katalogeintrag oder Objekt
/// zwischenzeitlich fehlen). Der Agent wird im Folgetick geweckt und wählt neu
/// (nicht im selben Tick: `Decide` läuft vor `Execute`).
///
/// Die Abfrage `running` bleibt zwischen den Läufen bestehen: Neu aufgebaut ginge sie jedes Mal
/// alle Archetypen durch, und die werden mit jeder Art von Bewohner mehr.
pub fn advance_interactions(
    world: &mut World,
    running: &mut QueryState<(Entity, &Agent, &ActiveInteraction)>,
) {
    let now = world.resource::<Clock>().now;

    let mut finished_rows: Vec<(AgentId, Entity, ActiveInteraction)> = {
        crate::trace_span!("interactions_scan");
        running
            .iter(world)
            .filter(|(_, _, act)| now >= act.ends_at)
            .map(|(e, a, act)| (a.id, e, act.clone()))
            .collect()
    };
    finished_rows.sort_by_key(|(id, _, _)| *id);
    // Ausfälle nach Nutzung (Issue #54): Flag sofort, Defekt nach der Schleife.
    let mut failed: Vec<ObjectId> = Vec::new();
    // Wo jemand bezahlt hat, und wo der Spieler dabei bediente (Notiz 0076). Wer von beiden
    // zuerst an der Reihe ist, hängt an den IDs; gewertet wird deshalb nach der Schleife.
    let mut paid: Vec<ObjectId> = Vec::new();
    let mut attended: Option<(Entity, ObjectId, Option<u16>)> = None;

    for (agent_id, agent_entity, active) in finished_rows {
        // Veraltete Zeile: Die Interaktion wurde in diesem Durchlauf schon
        // beendet oder abgebrochen (Mehrpersonen-Interaktionen, Issue #48).
        let current = world.get::<ActiveInteraction>(agent_entity);
        if !current.is_some_and(|c| {
            c.object_id == active.object_id
                && c.item == active.item
                && c.interaction_id == active.interaction_id
                && c.started_at == active.started_at
                && c.ends_at == active.ends_at
        }) {
            continue;
        }
        let interaction = world
            .resource::<ObjectCatalog>()
            .interactions
            .get(&active.interaction_id)
            .cloned();
        // Bei mehreren Akteuren wirken Objekt-, Geld- und Wareneffekte genau
        // einmal, beim Mitglied im ersten Slot der Akteurliste; Bedürfnisse
        // bei jedem.
        let applies_once = interaction
            .as_ref()
            .is_none_or(|i| pays_once(i, &active.slot));
        // Waren und Geld zuerst (Issue #49, Entwurf 3.3): Plan, Trockenprüfung
        // und Buchung, bevor sich irgendetwas ändert. Scheitert eins davon,
        // endet die Interaktion ohne Abschlusseffekte.
        let settled = match interaction.as_ref().filter(|_| applies_once) {
            Some(interaction) => {
                match settle_goods_and_money(world, agent_entity, &active, interaction) {
                    Ok(settled) => settled,
                    Err(reason) => {
                        // Vorher: Der Abbruch übernähme sonst anteilig, und
                        // am Ende wäre das alles.
                        world.resource_mut::<ItemClaims>().release(agent_id);
                        crate::execution::fail_interaction(world, agent_id, agent_entity, reason);
                        continue;
                    }
                }
            }
            None => Settled::default(),
        };
        let gains = interaction
            .as_ref()
            .map(over_time_gains)
            .unwrap_or_default();
        let rates = agent_rates(world, agent_entity).into_owned();

        let mut needs = world.get::<Needs>(agent_entity).cloned();
        if let Some(needs) = needs.as_mut() {
            advance_needs(needs, active.ends_at, &rates, &gains);
        }

        let wear = world
            .get::<SmartObject>(active.object_entity)
            .and_then(|o| {
                world
                    .resource::<crate::maintenance::WearCatalog>()
                    .0
                    .get(&o.type_id)
                    .copied()
            });
        // Reparaturqualität (Issue #54, Entwurf 3.6): nur für
        // `SetCondition { by_quality: true }`, aus dem Zufall des Handelnden.
        // Andere Interaktionen ziehen nicht.
        let quality = interaction
            .as_ref()
            .filter(|i| applies_once && crate::craft::quality_drawn(i))
            .and_then(|_| {
                active.quality.or_else(|| {
                    let mut rng = world.get_mut::<AgentRng>(agent_entity)?;
                    Some((rng.0.next_u64() % 1001) as u16)
                })
            });
        let mut obj_state = world.get_mut::<ObjectState>(active.object_entity);
        if let (Some(interaction), Some(needs)) = (interaction.as_ref(), needs.as_mut()) {
            let state = obj_state.as_deref_mut().filter(|_| applies_once);
            apply_completion_effects(interaction, needs, state, quality);
            // Verzehr (`ConsumeTag`): Gewinne des Warentyps wie `ChangeNeed`.
            for (need_id, delta) in &settled.plan.gains {
                let entry = needs.values.entry(need_id.clone()).or_insert(0.0);
                *entry = (*entry + *delta as f32).clamp(0.0, 100.0);
            }
        }
        // Issue #54 (Entwurf 3.1): Verschleiß je Nutzung, dann Ausfallwurf
        // (nur aktive Objekte; passive würfeln im Tagestakt, 3.3). Nur beim
        // zahlenden/ersten Mitglied, nicht bei Reparaturen
        // (`SetCondition`) und nicht am Behälter eines Gegenstands
        // (Issue #79). Das Flag steht sofort, im selben
        // Zugriff: `finish_interaction` kann im selben Tick den nächsten
        // Schritt am selben Objekt starten und muss es schon kaputt sehen.
        if let (Some(spec), Some(interaction), Some(state)) = (
            wear.filter(|_| applies_once && active.item.is_none()),
            interaction.as_ref(),
            obj_state.as_deref_mut(),
        ) && !crate::maintenance::sets_condition(interaction)
        {
            crate::maintenance::wear_on_use(state, &spec);
            if !spec.passive() && crate::maintenance::failure_roll_state(state, &spec) {
                state.set_flag(crate::household::BROKEN_FLAG, true);
                failed.push(active.object_id);
            }
        }
        // Reparatur abgeschlossen (Issue #54, Entwurf 6.6): Der Zustand ist
        // gesetzt und das Objekt nicht mehr kaputt.
        let repaired = applies_once
            && interaction
                .as_ref()
                .is_some_and(crate::maintenance::sets_condition)
            && obj_state
                .as_deref()
                .is_some_and(|s| !crate::household::is_broken(s));
        if let Some(state) = obj_state.as_deref_mut() {
            state.occupied_slots.remove(&active.slot);
        }
        // Slot frei: Wer vorne in einer Schlange wartet, kann bedient werden.
        crate::queues::touch_object(world, active.object_id);

        if let Some(needs) = needs {
            *world.get_mut::<Needs>(agent_entity).expect("eben gelesen") = needs;
        }
        let too_much = crate::status::drink_alcohol(world, agent_entity, settled.plan.alcohol);
        if too_much {
            crate::player::drank_too_much(world, agent_entity, &active);
        }
        world.entity_mut(agent_entity).remove::<ActiveInteraction>();
        world.resource_mut::<InteractionSchedule>().remove(agent_id);
        release_item(world, agent_id, &active);
        world.resource_mut::<ItemClaims>().release(agent_id);
        // Regulär beendet: Das Mitglied verlässt seinen Joint, auch wenn der
        // Task mit dem nächsten Schritt weiterläuft.
        crate::joint::leave_joint(world, agent_id);
        let outcome = record_goods(world, agent_id, agent_entity, &active, settled);
        // Reparaturweg nach den Effekten und vor dem nächsten Schritt: Auftrag
        // abrechnen (Variante b, O20), Defekt schließen.
        if repaired {
            crate::craft::on_repaired(world, Some(agent_id), active.object_id, now);
        }
        // Status-Effekte (`SetStatus`, Issue #57) vor dem nächsten Schritt und
        // der nächsten Wahl, die sie schon sehen. Nur beim ersten Akteur.
        if let Some(interaction) = interaction.as_ref().filter(|_| applies_once) {
            crate::status::apply_set_status(world, agent_entity, active.object_id, interaction);
            crate::player::job::apply_effects(
                world,
                agent_id,
                agent_entity,
                active.object_entity,
                interaction,
            );
            crate::player::gig::apply_effects(world, agent_id, agent_entity, interaction);
            crate::player::lodging::apply_effects(world, agent_id, agent_entity, interaction);
            crate::player::estate::apply_effects(world, agent_entity, interaction);
        }
        // Schritt beendet: nächster Schritt im selben Tick oder, nach dem
        // letzten, Neuwahl im Folgetick (Auslöser „Task beendet“). Genommene
        // und bezahlte Posten gehen an den Schritt (`bind`, Entlastung).
        crate::execution::finish_interaction(world, agent_id, agent_entity, now, outcome);
        crate::player::recap::interaction_ended(world, agent_entity, &active, now);
        if interaction.is_some_and(|i| i.effects.contains(&Effect::PayForGoods)) {
            if applies_once {
                paid.push(active.object_id);
            } else if crate::player::is_player(world, agent_entity) {
                attended = Some((agent_entity, active.object_id, active.quality));
            }
        }
    }
    if let Some((player, object, quality)) = attended.filter(|(_, o, _)| paid.contains(o)) {
        crate::player::job::served(world, player, object, quality);
    }
    // Defekte in `ObjectId`-Reihenfolge; `settle_queues` folgt in der Kette.
    failed.sort_unstable();
    failed.dedup();
    for object in failed {
        crate::maintenance::register_failure(world, object, crate::maintenance::FailureOrigin::Use);
    }
}

/// Ergebnis von Waren und Geld im Abschluss: der übernommene Plan und die
/// IDs, an denen seine Änderungen enden.
#[derive(Default)]
struct Settled {
    plan: goods::GoodsPlan,
    ids: Vec<ItemId>,
    /// Pfandwert des Leerguts, das ein Automat annahm.
    returned_value: Money,
}

/// Abschluss für das zahlende Mitglied, Schritte 1–3 aus Entwurf #49, 3.3:
///
/// 1. Waren-Plan aus der Welt und Trockenprüfung (`Items::check`). Scheitert
///    eins, hat sich seit dem Start etwas geändert: `ContractFailed`, vor
///    jeder Buchung. An einem Gegenstand (Issue #79) kommt der Plan aus
///    `item_actions::settle`; ist er weg, heißt der Grund `ItemGone`.
/// 2. Geld: Warenpreis als eine Buchung, dann `TransferMoney`. Ein
///    Fehlbetrag heißt `InsufficientFunds`; jeder andere abgelehnte Grund
///    hätte der Vertrag verhindert (`ContractFailed`, `debug_assert`).
/// 3. Ware übernehmen. Das kann nach der Trockenprüfung nicht scheitern;
///    eine Rückbuchung gibt es deshalb nicht.
///
/// Im Fehlerfall ist nichts geändert, weder Geld noch Ware.
fn settle_goods_and_money(
    world: &mut World,
    agent_entity: Entity,
    active: &ActiveInteraction,
    interaction: &Interaction,
) -> Result<Settled, crate::execution::AbortReason> {
    use crate::execution::AbortReason;
    let plan = if let Some(item) = active.item {
        crate::item_actions::settle(world, agent_entity, active, interaction, item)?
    } else if goods::has_goods_effects(interaction) {
        goods::plan_in_world(world, agent_entity, active.object_entity, interaction)
            .map_err(|_| AbortReason::ContractFailed)?
    } else {
        goods::GoodsPlan::default()
    };
    if !plan.changes.is_empty() {
        world
            .resource::<goods::Items>()
            .check(&plan.changes)
            .map_err(|_| AbortReason::ContractFailed)?;
    }
    if let Err(err) = crate::economy::apply_money_effects(
        world,
        agent_entity,
        active.object_entity,
        interaction,
        &plan,
        active.ends_at,
    ) {
        debug_assert!(
            matches!(err, crate::economy::BookingError::InsufficientFunds { .. }),
            "Warenbuchung abgelehnt, die der Vertrag hätte verhindern müssen: {err}"
        );
        return Err(crate::economy::purchase_abort_reason(&err));
    }
    let ids = if plan.changes.is_empty() {
        Vec::new()
    } else {
        world
            .resource_mut::<goods::Items>()
            .apply(&plan.changes)
            .expect("Warenänderungen vorher geprüft")
            .ids
    };
    #[cfg(any(test, feature = "test-hooks"))]
    crate::item_actions::note_body_drop(world, agent_entity, &plan, &ids);
    // Herstellung (Issue #51): Zähler am Betrieb, Auslagen markiert.
    crate::business::record_production(world, &plan);
    let returned_value =
        crate::business::record_returned_deposit(world, active.object_entity, &plan, &ids);
    Ok(Settled {
        plan,
        ids,
        returned_value,
    })
}

/// Schritt 6 aus Entwurf #49, 3.3: Verkaufszähler (Zustand) und, wenn der
/// Agent einen Task hat, die Ereignisse `GoodsTaken` und `GoodsPaid` (nur
/// für Monitor und Tagesablauf). Liefert, was der Schritt davon braucht
/// (Schritt 7: genommener und bezahlte Posten). Den Gegenstand der
/// Interaktion `active` (Issue #79) aufzuheben oder umzulagern ist kein
/// `GoodsTaken`.
fn record_goods(
    world: &mut World,
    agent_id: AgentId,
    agent_entity: Entity,
    active: &ActiveInteraction,
    settled: Settled,
) -> crate::execution::StepOutcome {
    use crate::execution::TaskEventKind;
    let item = active.item;
    let Settled {
        plan,
        ids,
        returned_value,
    } = settled;
    let taken = plan.bind_change.and_then(|i| ids.get(i).copied());
    let is_move = plan
        .bind_change
        .is_some_and(|i| matches!(plan.changes[i], goods::ItemChange::Move { .. }));
    let outcome = crate::execution::StepOutcome {
        taken,
        moved: item.zip(taken).filter(|(from, to)| is_move && from != to),
        paid: plan.paid.iter().filter_map(|h| h.item).collect(),
    };
    let mut events = Vec::new();
    if let Some(item) = taken.filter(|_| item.is_none()) {
        let good = world
            .resource::<goods::Items>()
            .get(item)
            .map(|i| i.good.clone())
            .unwrap_or_default();
        events.push(TaskEventKind::GoodsTaken { item, good });
    }
    // Pfand ist kein Umsatz (Issue #79); `GoodsPaid` nennt den gezahlten Betrag.
    if let Some((_, business)) = plan.payment.as_ref().filter(|_| !plan.paid.is_empty()) {
        let paid = goods::paid_by_good(&plan.paid);
        world.resource_mut::<goods::Items>().record_sale(
            business,
            &paid,
            plan.price - plan.deposit,
        );
        crate::business::record_collected_deposit(world, business, plan.deposit);
        events.push(TaskEventKind::GoodsPaid {
            business: business.clone(),
            goods: paid,
            amount: plan.price,
        });
    }
    note_empties(world, agent_id, agent_entity, &plan, returned_value);
    note_collected(world, agent_id, active, goods::units(&plan.collected));
    // Haushaltsaufgabe erledigt, wenn gebucht wurde (Issue #52).
    crate::household::on_settled(world, agent_id, agent_entity, &plan);
    if events.is_empty() {
        return outcome;
    }
    if let Some(task) = world
        .get::<crate::execution::CurrentTask>(agent_entity)
        .cloned()
    {
        for kind in events {
            crate::execution::emit(world, agent_id, &task, kind);
        }
    }
    outcome
}

/// Meldet dem Report neues Leergut mit Pfand und ausgezahltes Pfand (Issue #79).
fn note_empties(
    world: &mut World,
    agent: AgentId,
    agent_entity: Entity,
    plan: &goods::GoodsPlan,
    value: Money,
) {
    use goods::empties::{Buyer, EmptiesEventKind, EmptiesEvents};
    let catalog = world.resource::<goods::GoodsCatalog>();
    let here = world.get::<crate::ai::Location>(agent_entity);
    let rests = plan.changes.iter().filter_map(|change| match change {
        goods::ItemChange::Create {
            good,
            reason: goods::CreateReason::Remains,
            ..
        } if catalog.unit_deposit(good).is_positive() => Some(EmptiesEventKind::New {
            good: good.clone(),
            place: here?.place,
            buyer: Buyer::Resident,
        }),
        _ => None,
    });
    let payout = plan.payout.as_ref().filter(|p| p.2.is_positive());
    let paid = payout.map(|(_, household, amount)| EmptiesEventKind::PaidOut {
        agent,
        household: household.clone(),
        amount: *amount,
        value,
        units: goods::units(&plan.returned),
    });
    let gain = payout.map(|p| p.2);
    let kinds: Vec<EmptiesEventKind> = rests.chain(paid).collect();
    let now = world.resource::<Clock>().now;
    let mut events = world.resource_mut::<EmptiesEvents>();
    for kind in kinds {
        events.push(now, kind);
    }
    if let Some(amount) = gain {
        crate::player::note_deposit(world, agent_entity, amount);
    }
}

/// Meldet dem Report, dass `agent` mit `active` einen ganzen Außenbereich
/// abgesucht hat (Issue #79); andere Interaktionen melden nichts.
fn note_collected(world: &mut World, agent: AgentId, active: &ActiveInteraction, units: u32) {
    use goods::empties::{EmptiesEventKind, EmptiesEvents};
    let interactions = &world.resource::<ObjectCatalog>().interactions;
    let scope = interactions
        .get(&active.interaction_id)
        .and_then(city_content::collect_scope);
    if scope != Some(CollectScope::Place) {
        return;
    }
    let Some(place) = world
        .get::<SmartObject>(active.object_entity)
        .map(|o| o.place)
    else {
        return;
    };
    let now = world.resource::<Clock>().now;
    let kind = EmptiesEventKind::Collected {
        agent,
        place,
        units,
    };
    world.resource_mut::<EmptiesEvents>().push(now, kind);
}

/// Beendet eine laufende Interaktion vorzeitig (Abbruch des Tasks, z. B.
/// Höchstdauer erreicht): Effekte über die Zeit gelten anteilig bis jetzt,
/// mit den Abbauraten des Agenten wie beim Abschluss, Abschlusseffekte
/// nicht; der Slot wird frei, ebenso ein Gegenstand, den er gerade aufhob.
/// Was er trägt, behält er, und vom beanspruchten Leergut bekommt er den Anteil
/// der verstrichenen Zeit. Ohne laufende Interaktion passiert nichts. Den
/// Joint einer Mehrpersonen-Interaktion verlässt der Agent erst in
/// `execution::drop_task`.
pub(crate) fn cancel_interaction(world: &mut World, agent_id: AgentId, agent_entity: Entity) {
    let Some(active) = world.get::<ActiveInteraction>(agent_entity).cloned() else {
        return;
    };
    let now = world.resource::<Clock>().now;
    let gains = world
        .resource::<ObjectCatalog>()
        .interactions
        .get(&active.interaction_id)
        .map(over_time_gains)
        .unwrap_or_default();
    let rates = agent_rates(world, agent_entity).into_owned();
    if let Some(mut needs) = world.get_mut::<Needs>(agent_entity) {
        advance_needs(&mut needs, now.min(active.ends_at), &rates, &gains);
    }
    if let Some(mut state) = world.get_mut::<ObjectState>(active.object_entity)
        && state.occupied_slots.get(&active.slot) == Some(&agent_id)
    {
        state.occupied_slots.remove(&active.slot);
    }
    world.entity_mut(agent_entity).remove::<ActiveInteraction>();
    world.resource_mut::<InteractionSchedule>().remove(agent_id);
    release_item(world, agent_id, &active);
    collect_claimed_share(world, agent_id, agent_entity, &active);
    crate::queues::touch_object(world, active.object_id);
}

/// Abbruch beim Sammeln (Issue #79): Der Anspruch endet, sein Anteil bis jetzt
/// geht an `agent_id`, über denselben Plan wie beim Abschluss. Geht der nicht
/// mehr auf, bleibt alles liegen.
fn collect_claimed_share(
    world: &mut World,
    agent_id: AgentId,
    agent_entity: Entity,
    active: &ActiveInteraction,
) {
    let now = world.resource::<Clock>().now;
    let any = world
        .resource_mut::<ItemClaims>()
        .cut(agent_id, now, active.ends_at);
    let interaction = world
        .resource::<ObjectCatalog>()
        .interactions
        .get(&active.interaction_id)
        .filter(|i| any && city_content::collects_deposit(i));
    let plan = interaction
        .and_then(|i| goods::plan_in_world(world, agent_entity, active.object_entity, i).ok());
    world.resource_mut::<ItemClaims>().release(agent_id);
    // `apply` prüft alles, bevor es etwas ändert.
    let taken = plan.filter(|plan| {
        let mut items = world.resource_mut::<goods::Items>();
        items.apply(&plan.changes).is_ok()
    });
    let units = taken.map_or(0, |plan| goods::units(&plan.collected));
    note_collected(world, agent_id, active, units);
}

/// Gibt den Gegenstand frei, den `agent_id` in der beendeten Interaktion
/// `active` aufhob (Issue #79). Eine andere Reservierung hält er dabei nicht.
fn release_item(world: &mut World, agent_id: AgentId, active: &ActiveInteraction) {
    if active.item.is_some() {
        world.resource_mut::<Reservations>().release(agent_id);
    }
}

/// Weckzeit vor Schichtbeginn zusätzlich zur Wegzeit (Notizen 0012, 0013,
/// 0015): 5 min Vorlauf zum Aufbruch ([`crate::ai::DUTY_LEAD_TICKS`]) und
/// 60 min für Bad und Frühstück. Mit dem Wecker beginnt die Morgenroutine,
/// auch wenn der Schlafblock im Plan noch läuft.
pub const WAKE_BUFFER_TICKS: u64 = 65 * SimTime::TICKS_PER_MINUTE;

/// Weckreiz des Spielers im Autopilot (`autopilot_wakes_below`, Notiz 0107): Ist seine Wohnung
/// kalt, sinkt im Schlaf die Behaglichkeit, und er steht auf, bevor sie kritisch wird. Bewohner
/// schlafen durch, sonst fänden sie vor der Schicht womöglich keinen Schlaf mehr.
fn autopilot_wake(
    world: &World,
    agent_entity: Entity,
    interaction: &Interaction,
    needs: &Needs,
    now: SimTime,
) -> Option<SimTime> {
    let id = world.get::<Agent>(agent_entity)?.id;
    if interaction.autopilot_wakes_below.is_empty() || !crate::player::is_on_autopilot(world, id) {
        return None;
    }
    let rates = agent_rates(world, agent_entity);
    let wakes = &interaction.autopilot_wakes_below;
    need_wake_time(wakes, interaction, needs, &rates, now)
        .filter(|&at| at >= now + crate::ai::MIN_ALARM_WINDOW_TICKS)
}

/// Weckreiz (Notiz 0016): frühester Zeitpunkt ab `now`, an dem eines der
/// Bedürfnisse aus `wakes` (`interaction.wake_below`) während der Interaktion unter
/// seinen Wert fiele. `needs` gilt zum Zeitpunkt `now`. Liegt ein Bedürfnis
/// schon darunter, ist das `now`. `None`, wenn keines je darunter fällt.
pub(crate) fn need_wake_time(
    wakes: &BTreeMap<String, f32>,
    interaction: &Interaction,
    needs: &Needs,
    rates: &NeedRates,
    now: SimTime,
) -> Option<SimTime> {
    wakes
        .iter()
        .filter_map(|(need, &level)| {
            let value = *needs.values.get(need)?;
            if value <= level {
                return Some(now);
            }
            let decay = rates.0.get(need).copied().unwrap_or(0.0);
            let net = over_time_gain(interaction, need) - decay;
            if net >= 0.0 {
                return None;
            }
            let hours = f64::from(value - level) / f64::from(-net);
            Some(now + (hours * SimTime::TICKS_PER_HOUR as f64) as u64)
        })
        .min()
}

/// Weckreiz nach einer Änderung der Abbauraten (Raumklima 2.7, Notiz 0023):
/// Fiele ein Bedürfnis aus `wake_below` mit den neuen Raten früher unter
/// seine Schwelle, endet die laufende Interaktion früher, frühestens im
/// nächsten Tick. Ein späterer Weckreiz verlängert sie nicht; das gezogene
/// Ende und der Wecker vor der Schicht bleiben damit Obergrenzen. Nur für
/// NPCs (der Aufrufer prüft das).
pub(crate) fn rewake_after_rate_change(world: &mut World, agent_entity: Entity) {
    let now = world.resource::<Clock>().now;
    let Some(active) = world.get::<ActiveInteraction>(agent_entity).cloned() else {
        return;
    };
    // Mehrpersonen-Interaktionen enden für alle Mitglieder gemeinsam; ein
    // Weckreiz eines Mitglieds kürzt sie nicht (Issue #48).
    if world
        .get::<Agent>(agent_entity)
        .is_some_and(|a| world.resource::<Joints>().contains(a.id))
    {
        return;
    }
    let Some(interaction) = world
        .resource::<ObjectCatalog>()
        .interactions
        .get(&active.interaction_id)
        .filter(|i| !i.wake_below.is_empty())
        .cloned()
    else {
        return;
    };
    let rates = agent_rates(world, agent_entity).into_owned();
    let gains = over_time_gains(&interaction);
    let Some(needs) = world
        .get::<Needs>(agent_entity)
        .map(|n| needs_at(n, now, &rates, &gains))
    else {
        return;
    };
    let Some(wake) = need_wake_time(&interaction.wake_below, &interaction, &needs, &rates, now)
    else {
        return;
    };
    shorten_interaction(world, agent_entity, wake.max(now + 1));
}

/// Lässt die laufende Interaktion schon bei `ends_at` enden (regulär, mit
/// Abschlusseffekten). Verlängert nie.
fn shorten_interaction(world: &mut World, agent_entity: Entity, ends_at: SimTime) {
    let Some(agent_id) = world.get::<Agent>(agent_entity).map(|a| a.id) else {
        return;
    };
    let at_item = match world.get_mut::<ActiveInteraction>(agent_entity) {
        Some(mut act) if ends_at < act.ends_at => {
            act.ends_at = ends_at;
            act.item.is_some()
        }
        _ => return,
    };
    // Die Reservierung des Gegenstands folgt dem Ende (`reservations`).
    if at_item {
        world
            .resource_mut::<Reservations>()
            .renew(agent_id, ends_at);
    }
    world
        .resource_mut::<InteractionSchedule>()
        .record(agent_id, ends_at);
    crate::execution::reschedule_interaction_end(world, agent_id, agent_entity, ends_at);
}

/// Feierabend nach der Freigabe gehaltenen Personals (Issue #100, Notiz
/// 0052): Eine laufende Pflicht wurde beim Start auf das gehaltene Blockende
/// geklemmt ([`clamp_end`]) und endet jetzt mit dem neuen Planende
/// `block_end`, frühestens im nächsten Tick. Unberührt bleiben andere
/// Interaktionen (Essen, Toilette), Spieler und Mehrpersonen-Interaktionen:
/// Die Kasse endet für alle gemeinsam.
pub(crate) fn end_duty_at_block_end(world: &mut World, agent_entity: Entity, block_end: SimTime) {
    let now = world.resource::<Clock>().now;
    if crate::player::by_hand(world, agent_entity)
        || world
            .get::<Agent>(agent_entity)
            .is_some_and(|a| world.resource::<Joints>().contains(a.id))
    {
        return;
    }
    let on_duty = world
        .get::<ActiveInteraction>(agent_entity)
        .and_then(|active| {
            world
                .resource::<ObjectCatalog>()
                .interactions
                .get(&active.interaction_id)
        })
        .is_some_and(|interaction| is_duty(world, agent_entity, interaction));
    if on_duty {
        shorten_interaction(world, agent_entity, block_end.max(now + 1));
    }
}

/// Ist `interaction` eine Pflicht der Rolle des Agenten?
fn is_duty(world: &World, agent_entity: Entity, interaction: &Interaction) -> bool {
    crate::ai::agent_role(world, agent_entity)
        .is_some_and(|(_, def)| interaction.tags.iter().any(|t| def.duty_tags.contains(t)))
}

/// Ende des harten Arbeitsblocks, in dem `now` liegt, wenn `interaction` eine
/// Pflicht der Rolle des Agenten ist (Notiz 0016). Sonst `None`.
fn duty_block_end(
    world: &World,
    agent_entity: Entity,
    interaction: &Interaction,
    now: SimTime,
) -> Option<SimTime> {
    if !is_duty(world, agent_entity, interaction) {
        return None;
    }
    let block = world.get::<DayPlans>(agent_entity)?.block_at(now)?;
    (block.kind == BlockKind::Work && block.hardness == BlockHardness::Hard).then(|| {
        SimTime(now.day() * SimTime::TICKS_PER_DAY)
            + u64::from(block.end_minute) * SimTime::TICKS_PER_MINUTE
    })
}

/// Weckzeit eines NPCs, der an `from` liegt: nächster Schichtbeginn nach `now`
/// ([`DayPlans::next_shift_start`]), abzüglich des Wegs zum Arbeitsplatz und
/// [`WAKE_BUFFER_TICKS`]. `None` ohne Rolle, Arbeitsplatz, Weg oder kommende
/// Schicht in den bekannten Plänen; dann gibt es keinen Wecker.
pub(crate) fn wake_time_before_work(
    world: &World,
    agent_entity: Entity,
    from: PlaceId,
    now: SimTime,
) -> Option<SimTime> {
    let workplace = current_role(world, agent_entity)?.workplace?;
    let shift_start = world.get::<DayPlans>(agent_entity)?.next_shift_start(now)?;
    let ctx = crate::ai::agent_access(world, agent_entity);
    let route = world
        .resource::<crate::ai::PlaceIndex>()
        .route_ticks(from, workplace, &ctx)?;
    Some(SimTime::from_ticks(
        shift_start
            .ticks()
            .saturating_sub(route + WAKE_BUFFER_TICKS),
    ))
}

/// Ein Schlafender hat eine Schicht bekommen, die es beim Hinlegen noch nicht gab: Der Wecker
/// davor ([`wake_time_before_work`]) gilt ab jetzt.
pub(crate) fn wake_for_work(world: &mut World, agent_entity: Entity) {
    let now = world.resource::<Clock>().now;
    let here = world
        .get::<crate::ai::Location>(agent_entity)
        .map(|l| l.place);
    let alarm = here.and_then(|here| wake_time_before_work(world, agent_entity, here, now));
    if let Some(alarm) = alarm {
        shorten_interaction(world, agent_entity, alarm.max(now + 1));
    }
}

/// Startet eine Ein-Schritt-Interaktion intern für `agent_entity` an `object_entity`,
/// nachdem alle Vertragsbedingungen (Modus, Raumzugang, Slot-Bindung, Flags,
/// Reservierung durch andere) geprüft wurden. Eine eigene Reservierung geht in
/// die Belegung über. `slot` wie bei [`prepare_start`].
///
/// Interne API für Simulationssysteme und Tests; Spiel- und Tool-Eingaben laufen
/// ausschließlich über `Intent::ChooseInteraction` (`CLAUDE.md`).
pub(crate) fn start_interaction_in_world(
    world: &mut World,
    agent_entity: Entity,
    object_entity: Entity,
    interaction_id: &str,
    slot: Option<&str>,
    ctx: InteractionContext,
    override_duration_ticks: Option<u64>,
) -> Result<SimTime, InteractionError> {
    let prep = prepare_start(
        world,
        agent_entity,
        object_entity,
        interaction_id,
        slot,
        ctx,
    )?;
    let now = world.resource::<Clock>().now;

    let duration_ticks = match override_duration_ticks {
        Some(ticks) => ticks,
        None if crate::player::gig::is_instant(world, agent_entity, &prep.interaction) => 1,
        None => {
            let mut rng = world
                .get_mut::<AgentRng>(agent_entity)
                .ok_or(InteractionError::AgentNotFound)?;
            let ticks = draw_duration_ticks(&mut rng.0, &prep.interaction) + prep.extra_ticks;
            crate::status::stretched(world, agent_entity, &prep.interaction, ticks)
        }
    };
    let ends_at = clamp_end(
        world,
        agent_entity,
        &prep.interaction,
        prep.place,
        now,
        now + duration_ticks,
    );

    occupy_slot(world, prep.agent_id, object_entity, &prep.slot_id);
    if let Some(items) = prep.claim {
        world
            .resource_mut::<ItemClaims>()
            .claim(prep.agent_id, items, now);
    }
    activate(
        world,
        agent_entity,
        prep.agent_id,
        prep.object_id,
        object_entity,
        prep.interaction.id,
        prep.slot_id,
        None,
        ends_at,
    );
    Ok(ends_at)
}

/// Geprüfter Start einer Interaktion (Ergebnis von [`prepare_start`]).
struct PreparedStart {
    agent_id: AgentId,
    object_id: ObjectId,
    place: PlaceId,
    interaction: Interaction,
    slot_id: String,
    /// Zuschlag je Gegenstand ([`goods::extra_ticks`]).
    extra_ticks: u64,
    /// Posten, die `CollectDeposit` am Ende nimmt; leer, wenn im Raum nichts
    /// liegt. `None` bei jeder anderen Interaktion.
    claim: Option<Vec<ItemId>>,
}

/// Darf der Agent in diesem Modus jetzt etwas beginnen? Liefert seine ID.
pub(crate) fn check_agent_free(
    world: &World,
    agent_entity: Entity,
    interaction_id: &str,
    mode: ExecutionMode,
) -> Result<AgentId, InteractionError> {
    let agent_id = world
        .get::<Agent>(agent_entity)
        .ok_or(InteractionError::AgentNotFound)?
        .id;
    if crate::player::by_hand(world, agent_entity) == (mode == ExecutionMode::Npc) {
        return Err(InteractionError::ModeNotAllowed {
            interaction: interaction_id.to_owned(),
            mode,
        });
    }
    // Wer am Slot einer Mehrpersonen-Interaktion wartet, ist ebenfalls
    // beschäftigt.
    if world.get::<ActiveInteraction>(agent_entity).is_some()
        || world.resource::<Joints>().contains(agent_id)
    {
        return Err(InteractionError::AgentBusy(agent_id));
    }
    Ok(agent_id)
}

/// Vertragsprüfung vor dem Start: Modus, freier Agent, angebotene
/// Interaktion, Slot des Agenten, Bedingungen und Reservierungen. Ohne
/// Seiteneffekte; die Reihenfolge der Prüfungen bestimmt, welcher Fehler
/// gemeldet wird. `slot`: der Slot des Ziels (Mehrpersonen-Interaktionen,
/// Ausweich-Slots); ohne ihn folgt der Akteur aus `ctx.is_staff` ([`actor_of`])
/// und nimmt seinen ersten freien Slot. Ist keiner frei, gilt der bevorzugte,
/// und die Prüfungen nennen den Grund.
fn prepare_start(
    world: &World,
    agent_entity: Entity,
    object_entity: Entity,
    interaction_id: &str,
    slot: Option<&str>,
    ctx: InteractionContext,
) -> Result<PreparedStart, InteractionError> {
    let agent_id = check_agent_free(world, agent_entity, interaction_id, ctx.mode)?;

    let (object_id, object_type_id, place) = {
        let obj = world
            .get::<SmartObject>(object_entity)
            .ok_or(InteractionError::ObjectNotFound)?;
        (obj.id, obj.type_id.clone(), obj.place)
    };

    let (object_def, interaction) = {
        let catalog = world.resource::<ObjectCatalog>();
        let object_def = catalog
            .objects
            .get(&object_type_id)
            .ok_or_else(|| InteractionError::UnknownObjectType(object_type_id.clone()))?;
        if !object_def
            .interactions
            .iter()
            .any(|id| id == interaction_id)
        {
            return Err(InteractionError::InteractionNotOffered {
                object_type: object_type_id,
                interaction: interaction_id.to_owned(),
            });
        }
        let interaction = catalog
            .interactions
            .get(interaction_id)
            .ok_or_else(|| InteractionError::UnknownInteraction(interaction_id.to_owned()))?;
        (object_def, interaction)
    };

    // Slot des Agenten (bei einem Akteur dessen Slot, Issue #48). Die
    // Fehler bleiben dieselben: ohne passenden Akteur `MissingSlot` mit
    // leerem Slot, fehlt der Slot am Typ, `MissingSlot` mit seiner ID. Ein
    // vorgegebener Slot muss einem Akteur gehören.
    let slot_id = match slot {
        Some(slot) => interaction
            .actors
            .iter()
            .any(|a| a.slots().any(|s| s == slot))
            .then(|| slot.to_owned()),
        None => {
            let side = ActorSide::Auto {
                is_staff: ctx.is_staff,
            };
            actor_of(object_def, interaction, side).map(|a| {
                let state = world.get::<ObjectState>(object_entity);
                let free = state.filter(|_| !a.or_slots.is_empty()).and_then(|state| {
                    a.slots()
                        .find(|s| slot_free_for(world, agent_id, object_id, state, s).is_ok())
                });
                free.unwrap_or(&a.slot).to_owned()
            })
        }
    }
    .ok_or_else(|| InteractionError::MissingSlot {
        object_type: object_def.id.clone(),
        slot: slot.unwrap_or_default().to_owned(),
    })?;
    let slot_def = object_def
        .slot(&slot_id)
        .ok_or_else(|| InteractionError::MissingSlot {
            object_type: object_def.id.clone(),
            slot: slot_id.clone(),
        })?;

    let state = world
        .get::<ObjectState>(object_entity)
        .ok_or(InteractionError::ObjectNotFound)?;
    // Warensicht aus der Welt (Issue #49), mit den Waren-Bindings des Tasks
    // in der Welt. Ist er hier veraltet (Schritt im selben Tick begonnen),
    // ändert das nur, welcher passende Posten zuerst gilt, nicht ob einer
    // passt.
    let task_items = goods::task_items_in_world(world, agent_entity);
    let actor = goods::ActorInWorld::of(world, agent_entity, &task_items)
        .ok_or(InteractionError::AgentNotFound)?;
    let object = goods::ObjectInWorld::of(world, object_entity, interaction)
        .ok_or(InteractionError::ObjectNotFound)?;
    check_interaction_conditions(
        interaction,
        state,
        &slot_id,
        slot_def.binding,
        ctx,
        &actor.view(),
        &object.view(),
        crate::tasks::goods_rules(world),
    )?;
    // Reservierungen gelten für alle Akteure, auch für den Spieler.
    world
        .resource::<Reservations>()
        .check(&SlotKey::new(object_id, slot_id.clone()).into(), agent_id)?;
    // Vordrängeln (Issue #48): nur Kundenseite einer Mehrpersonen-Interaktion.
    if let Some(queue) =
        crate::queues::queue_ahead(world, place, interaction, slot_def.binding, ctx.from_queue)
    {
        return Err(InteractionError::QueueAhead { queue });
    }
    let collects = city_content::collects_deposit(interaction);
    let (extra_ticks, claim) = if interaction.per_item.is_some() || collects {
        let catalog = world.resource::<goods::GoodsCatalog>();
        let plan = goods::plan_effects(interaction, &actor.view(), &object.view(), catalog)
            .map_err(InteractionError::Goods)?;
        let claim = collects.then(|| plan.collected.iter().filter_map(|h| h.item).collect());
        (goods::extra_ticks(interaction, &plan), claim)
    } else {
        (0, None)
    };

    Ok(PreparedStart {
        agent_id,
        object_id,
        place,
        interaction: interaction.clone(),
        slot_id,
        extra_ticks,
        claim,
    })
}

/// Dürfte `agent_entity` die Interaktion jetzt beginnen? Der Slot, den er bekäme,
/// oder der Grund dagegen. Ohne Seiteneffekte, dieselbe Prüfung wie beim Start.
pub(crate) fn check_start(
    world: &World,
    agent_entity: Entity,
    object_entity: Entity,
    interaction_id: &str,
    ctx: InteractionContext,
) -> Result<String, InteractionError> {
    prepare_start(
        world,
        agent_entity,
        object_entity,
        interaction_id,
        None,
        ctx,
    )
    .map(|p| p.slot_id)
}

/// Ende einer Interaktion eines Agenten: das gezogene Ende `ends_at`,
/// gekürzt durch Wecker vor der Schicht, planmäßige Weckzeit, Weckreiz und
/// Feierabend (nur NPCs). `place` ist der Ort des Ziels.
pub(crate) fn clamp_end(
    world: &World,
    agent_entity: Entity,
    interaction: &Interaction,
    place: PlaceId,
    now: SimTime,
    mut ends_at: SimTime,
) -> SimTime {
    let by_hand = crate::player::by_hand(world, agent_entity);
    if (interaction.ends_before_work || !interaction.wake_below.is_empty()) && !by_hand {
        // Wecker vor der Schicht (Notiz 0012), planmäßige Weckzeit am Ende
        // der Schlafenszeit (Notiz 0014) oder Weckreiz (Notiz 0016), je
        // nachdem, was früher kommt.
        let rates = agent_rates(world, agent_entity);
        let need_wake = world
            .get::<Needs>(agent_entity)
            .map(|n| needs_at(n, now, &rates, &NeedGains::new()))
            .and_then(|n| {
                let wake = need_wake_time(&interaction.wake_below, interaction, &n, &rates, now);
                wake.into_iter()
                    .chain(autopilot_wake(world, agent_entity, interaction, &n, now))
                    .min()
            });
        let before_work = interaction.ends_before_work.then(|| {
            [
                wake_time_before_work(world, agent_entity, place, now),
                world
                    .get::<DayPlans>(agent_entity)
                    .and_then(|p| p.bedtime_end(now)),
            ]
        });
        let alarm = before_work
            .into_iter()
            .flatten()
            .chain([need_wake])
            .flatten()
            .min();
        if let Some(alarm) = alarm {
            // Mindestens ein Tick, damit die Interaktion wie jede andere über
            // den Zeitplan endet.
            ends_at = ends_at.min(alarm.max(now + 1));
        }
    }
    // Feierabend (Notiz 0016): Eine Pflicht im Arbeitsblock endet mit ihm,
    // sonst überzieht z. B. ein Abschnitt der Pendelschicht um Stunden.
    if !by_hand && let Some(end) = duty_block_end(world, agent_entity, interaction, now) {
        ends_at = ends_at.min(end.max(now + 1));
    }
    ends_at
}

/// Belegt den Slot; die eigene Reservierung geht in die Belegung über.
fn occupy_slot(world: &mut World, agent_id: AgentId, object_entity: Entity, slot: &str) {
    if let Some(mut state) = world.get_mut::<ObjectState>(object_entity) {
        state.occupied_slots.insert(slot.to_owned(), agent_id);
    }
    world.resource_mut::<Reservations>().release(agent_id);
    if let Some(place) = world.get::<SmartObject>(object_entity).map(|o| o.place) {
        crate::queues::touch(world, place);
    }
}

/// Lässt die Interaktion für einen Agenten bis `ends_at` laufen: Bedürfnisse
/// bis jetzt fortschreiben (ab jetzt gelten andere Raten), dann
/// `ActiveInteraction` und Eintrag im [`InteractionSchedule`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn activate(
    world: &mut World,
    agent_entity: Entity,
    agent_id: AgentId,
    object_id: ObjectId,
    object_entity: Entity,
    interaction_id: String,
    slot: String,
    item: Option<ItemId>,
    ends_at: SimTime,
) {
    let now = world.resource::<Clock>().now;
    let rates = agent_rates(world, agent_entity).into_owned();
    if let Some(mut needs) = world.get_mut::<Needs>(agent_entity) {
        advance_needs(&mut needs, now, &rates, &NeedGains::new());
    }
    world.entity_mut(agent_entity).insert(ActiveInteraction {
        object_id,
        object_entity,
        interaction_id,
        slot,
        item,
        started_at: now,
        ends_at,
        quality: None,
    });
    world
        .resource_mut::<InteractionSchedule>()
        .record(agent_id, ends_at);
}

/// Ergebnis von [`start_or_join`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JoinOutcome {
    /// Die Interaktion läuft bis `ends_at` (bei mehreren Akteuren für alle).
    Started(SimTime),
    /// Slot belegt; die übrigen Pflicht-Akteure fehlen noch.
    Waiting,
}

/// Startet eine Interaktion oder tritt einer Mehrpersonen-Interaktion bei
/// (Issue #48, [`crate::joint`]). Bei einem Akteur ist das
/// [`start_interaction_in_world`] ohne Änderung, auch in Reihenfolge und Zahl
/// der Zufallswürfe. Hat er Ausweich-Slots, gilt der Slot des Ziels: Den hat er
/// reserviert.
///
/// Bei mehreren Akteuren prüft der Vertrag den Slot `slot` des Agenten (ohne
/// Vorgabe aus `ctx.is_staff`), belegt ihn und trägt den Agenten in den
/// Joint ein. Fehlen noch Pflicht-Slots, wartet er (`Waiting`, ohne
/// `ActiveInteraction`). Füllt er den letzten, beginnt die Interaktion für
/// alle Mitglieder: Die Dauer zieht nur er, das gemeinsame Ende ist das
/// Minimum der Klemmen je Mitglied, und die Wartenden wechseln in die
/// Interaktion (`execution::joint_started`).
pub(crate) fn start_or_join(
    world: &mut World,
    agent_entity: Entity,
    object_entity: Entity,
    interaction_id: &str,
    slot: Option<&str>,
    ctx: InteractionContext,
) -> Result<JoinOutcome, InteractionError> {
    let actors = world
        .resource::<ObjectCatalog>()
        .interactions
        .get(interaction_id)
        .map_or(&[][..], |i| &i.actors);
    if actors.len() <= 1 {
        let slot = slot.filter(|_| actors.iter().any(|a| !a.or_slots.is_empty()));
        return start_interaction_in_world(
            world,
            agent_entity,
            object_entity,
            interaction_id,
            slot,
            ctx,
            None,
        )
        .map(JoinOutcome::Started);
    }
    let prep = prepare_start(
        world,
        agent_entity,
        object_entity,
        interaction_id,
        slot,
        ctx,
    )?;
    let now = world.resource::<Clock>().now;
    occupy_slot(world, prep.agent_id, object_entity, &prep.slot_id);
    let key = JointKey {
        object: prep.object_id,
        interaction: prep.interaction.id.clone(),
    };
    let member = JointMember {
        agent: prep.agent_id,
        mode: ctx.mode,
        joined_at: now,
    };
    let members: Option<Vec<(AgentId, String)>> = {
        let mut joints = world.resource_mut::<Joints>();
        let joint = joints.join(key.clone(), prep.slot_id.clone(), member, now);
        prep.interaction
            .actors
            .iter()
            .all(|a| joint.members.contains_key(&a.slot))
            .then(|| {
                let mut members: Vec<(AgentId, String)> = joint
                    .members
                    .iter()
                    .map(|(slot, m)| (m.agent, slot.clone()))
                    .collect();
                members.sort_unstable();
                members
            })
    };
    let Some(members) = members else {
        // Der Joint hat sich geändert, und vielleicht fehlt jetzt Personal:
        // Ruf prüfen (`queues::settle_queues`).
        crate::events::sources_changed(world, None, Some(prep.object_id));
        crate::queues::touch(world, prep.place);
        return Ok(JoinOutcome::Waiting);
    };
    let members: Vec<(AgentId, Entity, String)> = {
        let index = &world.resource::<AgentIndex>().0;
        members
            .into_iter()
            .filter_map(|(id, slot)| index.get(&id).map(|&e| (id, e, slot)))
            .collect()
    };

    // Vollständig: Dauer genau einmal aus dem eigenen Zufallsstrom.
    let duration_ticks = {
        let mut rng = world
            .get_mut::<AgentRng>(agent_entity)
            .ok_or(InteractionError::AgentNotFound)?;
        let ticks = draw_duration_ticks(&mut rng.0, &prep.interaction);
        // Langsam ist, wer bedient, nicht die Kundin (sie steht im Vertrag zuerst).
        let customer = prep.interaction.actors.first().map(|a| a.slot.as_str());
        let staff = members.iter().find(|m| Some(m.2.as_str()) != customer);
        staff.map_or(ticks, |&(_, staff, _)| {
            crate::status::stretched(world, staff, &prep.interaction, ticks)
        })
    };
    let ends_at = members
        .iter()
        .map(|&(_, entity, _)| {
            clamp_end(
                world,
                entity,
                &prep.interaction,
                prep.place,
                now,
                now + duration_ticks,
            )
        })
        .min()
        .unwrap_or(now + duration_ticks);
    world.resource_mut::<Joints>().set_ends_at(&key, ends_at);
    crate::events::sources_changed(world, None, Some(prep.object_id));
    for (id, entity, slot) in &members {
        activate(
            world,
            *entity,
            *id,
            prep.object_id,
            object_entity,
            prep.interaction.id.clone(),
            slot.clone(),
            None,
            ends_at,
        );
    }
    let partners: Vec<(AgentId, Entity)> = members
        .iter()
        .filter(|(id, ..)| *id != prep.agent_id)
        .map(|&(id, entity, _)| (id, entity))
        .collect();
    crate::execution::joint_started(world, &partners, ends_at);
    Ok(JoinOutcome::Started(ends_at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::PlayerControlled;
    use crate::world::SimWorld;
    use city_content::{Actor, DurationSpec, GameDuration, Interruptibility};
    use std::path::Path;

    fn repo_registry() -> Registry {
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
    }

    /// Der frühere Eintrag eines Agenten zählt nach Verkürzen und Entfernen nicht mehr.
    #[test]
    fn next_end_follows_changes() {
        let mut schedule = InteractionSchedule::default();
        assert_eq!(schedule.next_end(), None);
        schedule.record(AgentId(1), SimTime(50));
        schedule.record(AgentId(2), SimTime(50));
        schedule.record(AgentId(3), SimTime(80));
        schedule.record(AgentId(3), SimTime(20));
        assert_eq!(schedule.next_end(), Some(SimTime(20)));
        schedule.record(AgentId(3), SimTime(90));
        assert_eq!(schedule.next_end(), Some(SimTime(50)));
        schedule.remove(AgentId(1));
        schedule.remove(AgentId(1));
        assert_eq!(schedule.next_end(), Some(SimTime(50)));
        schedule.remove(AgentId(2));
        assert_eq!(schedule.next_end(), Some(SimTime(90)));
        schedule.remove(AgentId(3));
        assert_eq!(schedule.next_end(), None);
        assert!(schedule.by_end.is_empty());
    }

    /// Der einzelne Gewinn ist bitgleich mit dem Eintrag in der ganzen Liste, auch wenn
    /// eine Interaktion ein Bedürfnis mehrfach nennt.
    #[test]
    fn single_gain_matches_all_gains() {
        let reg = repo_registry();
        let mut double = reg.interactions["bed.sleep"].clone();
        double
            .effects
            .push(Effect::ChangeNeedOverTime("energy".into(), 0.1));
        for interaction in reg.interactions.values().chain([&double]) {
            let all = over_time_gains(interaction);
            for need in reg.needs.keys() {
                let expected = all.get(need).copied().unwrap_or(0.0);
                let gain = over_time_gain(interaction, need);
                assert_eq!(
                    gain.to_bits(),
                    expected.to_bits(),
                    "{} {need}",
                    interaction.id
                );
            }
        }
    }

    #[test]
    fn sleeping_raises_energy_over_time_and_applies_completion_once() {
        let reg = repo_registry();
        let mut sim = SimWorld::new(42, &reg);
        let agent = sim.spawn_agent(AgentId(1));
        let bed = sim.spawn_object(ObjectId(1), "bed", PlaceId(0)).unwrap();

        // Startwerte senken, damit Energie- und Komfortgewinn nicht am Deckel (100) abgeschnitten werden.
        {
            let mut needs = sim.world_mut().get_mut::<Needs>(agent).unwrap();
            needs.values.insert("energy".into(), 20.0);
            needs.values.insert("comfort".into(), 40.0);
        }

        // Exakt 7 Spielstunden schlafen.
        let sleep_ticks = 7 * SimTime::TICKS_PER_HOUR;
        let ends_at = sim
            .start_interaction_with_duration(
                agent,
                bed,
                "bed.sleep",
                InteractionContext::npc(true, false),
                Some(sleep_ticks),
            )
            .unwrap();
        assert_eq!(ends_at, SimTime(sleep_ticks));

        // Nach 3,5 Stunden: Energie ist gestiegen (+12/h minus 4/h regulärer Abbau = +8/h -> ~+28),
        // aber der Abschlusseffekt (+10 Komfort) wurde noch NICHT angewendet.
        sim.run_until(SimTime(sleep_ticks / 2), true);
        // Gespeichert ist der Stand vom Start; der aktuelle Wert wird fortgeschrieben.
        let mid_needs = sim.needs_now(agent).unwrap();
        assert!(
            mid_needs.values["energy"] > 45.0 && mid_needs.values["energy"] < 51.0,
            "Energie zur Halbzeit unerwartet: {}",
            mid_needs.values["energy"]
        );
        assert!(
            (mid_needs.values["comfort"] - 40.0).abs() < 0.01,
            "Abschlusseffekt darf vor Ende nicht greifen: {}",
            mid_needs.values["comfort"]
        );
        assert!(
            !sim.world()
                .get::<ObjectState>(bed)
                .unwrap()
                .is_slot_free("sleep")
        );

        // Bis über das Ende hinaus laufen lassen (weitere 30 Minuten danach):
        // Abschlusseffekt (+10 Komfort) muss genau einmal greifen (40 -> 50) und der Slot frei sein.
        sim.run_until(ends_at + 30 * SimTime::TICKS_PER_MINUTE, true);
        let end_needs = sim.needs_now(agent).unwrap();
        assert!(
            (end_needs.values["comfort"] - 50.0).abs() < 0.01,
            "Abschlusseffekt (+10 Komfort) muss genau einmal greifen, ist {}",
            end_needs.values["comfort"]
        );
        assert!(
            end_needs.values["energy"] > 70.0,
            "Energie nach 7 h Schlaf muss deutlich gestiegen sein, ist {}",
            end_needs.values["energy"]
        );
        assert!(sim.world().get::<ActiveInteraction>(agent).is_none());
        assert!(
            sim.world()
                .get::<ObjectState>(bed)
                .unwrap()
                .is_slot_free("sleep")
        );
    }

    /// Issue #54 (Entwurf 3.6): `SetCondition` schreibt Tausendstel; ohne
    /// Qualität (heute immer) wie bisher `max`, mit Qualität linear zwischen
    /// `min` und `max`.
    #[test]
    fn set_condition_writes_milli_with_and_without_quality() {
        let repair = Interaction {
            id: "test.repair".into(),
            name: "Reparieren".into(),
            tags: vec!["repair".into()],
            actors: vec![Actor {
                slot: "sleep".into(),
                or_slots: Vec::new(),
                animation: "repair".into(),
            }],
            conditions: Vec::new(),
            duration: DurationSpec::Fixed(GameDuration::Minutes(20)),
            modes: vec![ExecutionMode::Npc],
            interruptible: Interruptibility::Priority(50),
            effects: vec![Effect::SetCondition {
                min: 55,
                max: 95,
                by_quality: true,
            }],
            advertises: BTreeMap::new(),
            ends_before_work: false,
            wake_below: BTreeMap::new(),
            autopilot_wakes_below: BTreeMap::new(),
            per_item: None,
        };
        let reg = repo_registry();
        let mut needs = Needs::default();
        let mut state = ObjectState::from_type(&reg.objects["bed"]);
        state.condition_milli = 12_345;
        apply_completion_effects(&repair, &mut needs, Some(&mut state), None);
        assert_eq!((state.condition_milli, state.condition()), (95_000, 95));
        for (q, expected) in [(0, 55_000), (500, 75_000), (1000, 95_000), (333, 68_320)] {
            apply_completion_effects(&repair, &mut needs, Some(&mut state), Some(q));
            assert_eq!(state.condition_milli, expected, "q = {q}");
        }
        assert_eq!(state.condition(), 68);
        // Ohne `by_quality` zählt die Qualität nicht.
        assert_eq!(condition_from_quality(55, 95, false, Some(0)), 95_000);
    }

    #[test]
    fn object_flag_broken_blocks_interactions() {
        let mut reg = repo_registry();
        // Reparatur-Interaktion mit Condition::ObjectFlag("broken") registrieren.
        reg.insert_interaction(Interaction {
            id: "bed.repair".into(),
            name: "Bett reparieren".into(),
            tags: vec!["repair".into()],
            actors: vec![Actor {
                slot: "sleep".into(),
                or_slots: Vec::new(),
                animation: "repair".into(),
            }],
            conditions: vec![Condition::ObjectFlag("broken".into())],
            duration: DurationSpec::Fixed(GameDuration::Minutes(20)),
            modes: vec![ExecutionMode::Npc, ExecutionMode::PlayerAuto],
            interruptible: Interruptibility::Priority(50),
            // Mit `SetCondition`: Nur so gilt das Heilwerden als Reparatur
            // (Ladeprüfung, Issue #54).
            effects: vec![
                Effect::SetFlag("broken".into(), false),
                Effect::SetCondition {
                    min: 80,
                    max: 80,
                    by_quality: false,
                },
            ],
            advertises: BTreeMap::new(),
            ends_before_work: false,
            wake_below: BTreeMap::new(),
            autopilot_wakes_below: BTreeMap::new(),
            per_item: None,
        })
        .unwrap();
        reg.objects
            .get_mut("bed")
            .unwrap()
            .interactions
            .push("bed.repair".into());
        reg.validate().unwrap();

        let mut sim = SimWorld::new(7, &reg);
        let agent = sim.spawn_agent(AgentId(1));
        let bed = sim.spawn_object(ObjectId(1), "bed", PlaceId(0)).unwrap();
        let ctx = InteractionContext::npc(true, false);

        // 1. Intaktes Bett (broken == false): ObjectFlag("broken") sperrt `bed.repair`.
        let err = sim
            .start_interaction(agent, bed, "bed.repair", ctx)
            .unwrap_err();
        assert_eq!(
            err,
            InteractionError::ConditionFailed(Condition::ObjectFlag("broken".into()))
        );

        // 2. Defektes Bett (broken == true): NotObjectFlag("broken") sperrt `bed.sleep`,
        //    während `bed.repair` nun erlaubt ist und das Flag nach Abschluss wieder löscht.
        sim.world_mut()
            .get_mut::<ObjectState>(bed)
            .unwrap()
            .set_flag("broken", true);
        let err_sleep = sim
            .start_interaction(agent, bed, "bed.sleep", ctx)
            .unwrap_err();
        assert_eq!(
            err_sleep,
            InteractionError::ConditionFailed(Condition::NotObjectFlag("broken".into()))
        );

        let repair_end = sim
            .start_interaction(agent, bed, "bed.repair", ctx)
            .unwrap();
        sim.run_until(repair_end + 1, true);
        assert!(
            !sim.world().get::<ObjectState>(bed).unwrap().flag("broken"),
            "SetFlag(\"broken\", false) muss nach Abschluss greifen"
        );
    }

    #[test]
    fn duplicate_object_id_is_rejected() {
        let reg = repo_registry();
        let mut sim = SimWorld::new(1, &reg);
        sim.spawn_object(ObjectId(5), "bed", PlaceId(0)).unwrap();
        assert_eq!(
            sim.spawn_object(ObjectId(5), "toilet", PlaceId(0)),
            Err(InteractionError::DuplicateObjectId(ObjectId(5)))
        );
    }

    #[test]
    fn execution_mode_and_slot_binding_are_enforced() {
        let reg = repo_registry();
        let mut sim = SimWorld::new(3, &reg);
        let npc = sim.spawn_agent(AgentId(1));
        let player = sim.spawn_agent(AgentId(2));
        sim.world_mut().entity_mut(player).insert(PlayerControlled);

        let oven = sim
            .spawn_object(ObjectId(1), "bakery_oven", PlaceId(0))
            .unwrap();
        let bed = sim.spawn_object(ObjectId(2), "bed", PlaceId(0)).unwrap();
        let workplace = sim
            .spawn_object(ObjectId(3), "outside_workplace", PlaceId(1))
            .unwrap();

        // Nicht-Personal darf keinen Staff-Slot (Backofen) belegen.
        assert_eq!(
            sim.start_interaction(npc, oven, "oven.bake", InteractionContext::npc(true, false)),
            Err(InteractionError::SlotBindingMismatch {
                slot: "bake".into(),
                binding: SlotBinding::Staff,
            })
        );
        // Personal darf den Backofen nutzen.
        sim.start_interaction(npc, oven, "oven.bake", InteractionContext::npc(true, true))
            .unwrap();

        // Spieler-Agent darf `bed.sleep` nicht im Modus `PlayerActive` starten.
        assert_eq!(
            sim.start_interaction(
                player,
                bed,
                "bed.sleep",
                InteractionContext {
                    mode: ExecutionMode::PlayerActive,
                    room_accessible: true,
                    is_staff: false,
                    customer_admitted: true,
                    from_queue: false,
                }
            ),
            Err(InteractionError::ModeNotAllowed {
                interaction: "bed.sleep".into(),
                mode: ExecutionMode::PlayerActive,
            })
        );
        // Spieler-Agent darf `work.commuter_shift` (nur `Npc`) nicht im Modus `PlayerAuto` starten.
        assert_eq!(
            sim.start_interaction(
                player,
                workplace,
                "work.commuter_shift",
                InteractionContext {
                    mode: ExecutionMode::PlayerAuto,
                    room_accessible: true,
                    is_staff: false,
                    customer_admitted: true,
                    from_queue: false,
                }
            ),
            Err(InteractionError::ModeNotAllowed {
                interaction: "work.commuter_shift".into(),
                mode: ExecutionMode::PlayerAuto,
            })
        );
    }

    #[test]
    fn slot_occupied_and_inaccessible_room_block_interaction() {
        let reg = repo_registry();
        let mut sim = SimWorld::new(11, &reg);
        let a1 = sim.spawn_agent(AgentId(1));
        let a2 = sim.spawn_agent(AgentId(2));
        let toilet = sim.spawn_object(ObjectId(1), "toilet", PlaceId(0)).unwrap();

        assert_eq!(
            sim.start_interaction(
                a1,
                toilet,
                "toilet.use",
                InteractionContext::npc(false, false)
            ),
            Err(InteractionError::RoomInaccessible)
        );
        sim.start_interaction(
            a1,
            toilet,
            "toilet.use",
            InteractionContext::npc(true, false),
        )
        .unwrap();
        assert_eq!(
            sim.start_interaction(
                a2,
                toilet,
                "toilet.use",
                InteractionContext::npc(true, false)
            ),
            Err(InteractionError::SlotOccupied {
                slot: "use".into(),
                by: AgentId(1),
            })
        );
    }

    #[test]
    fn advance_cleans_up_even_if_object_or_catalog_entry_disappears() {
        let reg = repo_registry();
        // Fall 1: Objekt wird während laufender Interaktion entfernt -> Agent-Effekte
        // greifen trotzdem, ActiveInteraction und Schedule werden bereinigt.
        let mut sim = SimWorld::new(5, &reg);
        let agent = sim.spawn_agent(AgentId(1));
        let toilet = sim.spawn_object(ObjectId(1), "toilet", PlaceId(0)).unwrap();
        sim.world_mut()
            .get_mut::<Needs>(agent)
            .unwrap()
            .values
            .insert("bladder".into(), 10.0);
        let end = sim
            .start_interaction_with_duration(
                agent,
                toilet,
                "toilet.use",
                InteractionContext::npc(true, false),
                Some(120),
            )
            .unwrap();
        sim.world_mut().despawn(toilet);
        sim.run_until(end + 1, true);
        assert!(sim.world().get::<ActiveInteraction>(agent).is_none());
        assert!(
            sim.world().get::<Needs>(agent).unwrap().values["bladder"] > 80.0,
            "Agent-Effekt (+80 Blase) muss auch ohne ObjectState greifen"
        );
        assert!(
            sim.world()
                .resource::<InteractionSchedule>()
                .next_end()
                .is_none()
        );

        // Fall 2: Katalog-Eintrag fehlt -> Slot wird freigegeben, Agent hängt nicht fest.
        let mut sim2 = SimWorld::new(6, &reg);
        let a2 = sim2.spawn_agent(AgentId(2));
        let bed = sim2.spawn_object(ObjectId(2), "bed", PlaceId(0)).unwrap();
        let end2 = sim2
            .start_interaction_with_duration(
                a2,
                bed,
                "bed.sleep",
                InteractionContext::npc(true, false),
                Some(100),
            )
            .unwrap();
        sim2.world_mut()
            .resource_mut::<ObjectCatalog>()
            .interactions
            .remove("bed.sleep");
        sim2.run_until(end2 + 1, true);
        assert!(sim2.world().get::<ActiveInteraction>(a2).is_none());
        assert!(
            sim2.world()
                .get::<ObjectState>(bed)
                .unwrap()
                .is_slot_free("sleep")
        );
        assert!(
            sim2.world()
                .resource::<InteractionSchedule>()
                .next_end()
                .is_none()
        );
    }

    #[test]
    fn interaction_fast_path_matches_full_run() {
        let reg = repo_registry();
        let run = |fast: bool| {
            let mut sim = SimWorld::new(99, &reg);
            let agent = sim.spawn_agent(AgentId(1));
            let bed = sim.spawn_object(ObjectId(1), "bed", PlaceId(0)).unwrap();
            sim.world_mut()
                .get_mut::<Needs>(agent)
                .unwrap()
                .values
                .insert("energy".into(), 25.0);
            // Absichtlich ungerade Dauer (nicht an NEEDS_PERIOD ausgerichtet).
            sim.start_interaction_with_duration(
                agent,
                bed,
                "bed.sleep",
                InteractionContext::npc(true, false),
                Some(1_337),
            )
            .unwrap();
            sim.run_until(SimTime(2_500), fast);
            sim.state_hash()
        };
        assert_eq!(run(false), run(true));
    }

    #[test]
    fn choose_interaction_intent_starts_player_interaction() {
        let reg = repo_registry();
        let mut sim = SimWorld::new(13, &reg);
        let player = sim.spawn_agent(AgentId(1));
        sim.world_mut().entity_mut(player).insert(PlayerControlled);
        // Der Spieler muss beim Bett stehen und dort wohnen.
        let home = PlaceId(0);
        let known = crate::ai::KnownPlaces {
            home: Some(home),
            ..Default::default()
        };
        sim.place_agent(player, home, known);
        let bed = sim.spawn_object(ObjectId(7), "bed", home).unwrap();

        sim.push_intent(
            SimTime(10),
            city_core::Intent::ChooseInteraction {
                object: ObjectId(7),
                interaction: "bed.sleep".into(),
            },
        )
        .unwrap();
        sim.run_until(SimTime(11), true);

        let active = sim
            .world()
            .get::<ActiveInteraction>(player)
            .expect("Intent muss Spieler-Interaktion gestartet haben");
        assert_eq!(active.object_id, ObjectId(7));
        assert_eq!(active.interaction_id, "bed.sleep");
        assert!(sim.inputs().pending_choices.is_empty());
        assert!(
            !sim.world()
                .get::<ObjectState>(bed)
                .unwrap()
                .is_slot_free("sleep")
        );
    }
}
