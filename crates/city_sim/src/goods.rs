//! Waren als Zustand (Issue #49, Umsetzungsplan 2.3; Vorgabe „Ort eines
//! Gegenstands“ aus #79; Entwurf Abschnitt 1).
//!
//! Jeder Posten hat genau einen Ort ([`ItemLocation`]), einen Eigentümer und
//! einen Status. Alle Posten liegen zentral in [`Items`], nach [`ItemId`]
//! sortiert; das Inventar einer Person oder eines Objekts ist ein
//! abgeleiteter Index. Orts- und Eigentumswechsel laufen ausschließlich über
//! [`Items::apply`], das erst alle Änderungen prüft und sie dann übernimmt.
//!
//! **Determinismus:** IDs vergibt ein Zähler im Zustand, nie wiederverwendet.
//! Zusammengefasst wird nur in Objekten (kleinere ID bleibt); ein abgeteilter
//! Teil bekommt eine neue ID, der Rest behält die alte. Getragene, lose und
//! herrenlose Posten werden nie zusammengefasst. Alles läuft in sequentiellen
//! Systemen; die Reihenfolge von Rückgaben (Bewegungen ganzer Posten in eine
//! Auslage) ändert das Ergebnis nicht.
//!
//! Enum-Varianten hier nur anhängen; jede hat eine feste Hash-Kennung
//! (`hash_tag`).

use crate::determinism::StateHasher;
use crate::economy::AccountId;
use crate::execution::AbortReason;
use crate::player::{GigRights, LodgingRights};
use bevy_ecs::prelude::*;
use city_content::{
    ContainerDef, DEPOSIT_TAG, GIG_CRATE_TAG, GoodsBalance, GoodsDef, Interaction, ItemSize,
    PAID_GOODS_TAG, Registry, UNPAID_GOODS_TAG, taken_good,
};
use city_core::rules::{CollectScope, Condition, Effect, GigStep};
use city_core::{AgentId, ItemId, Money, ObjectId, PlaceId, SimTime};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

pub mod carry;
pub mod claims;
pub mod empties;
pub(crate) mod ground;
pub mod loose;
pub use carry::{CarryCapacity, ItemRules};
pub use claims::{Claim, ItemClaims, Locks};
pub use loose::LoosePose;

// ---------------------------------------------------------------------------
// Ort, Status, Posten
// ---------------------------------------------------------------------------

/// Tragplatz. Varianten nur anhängen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CarrySlot {
    /// Tasche.
    Bag,
    /// Ein Handplatz trägt genau ein Stück (Issue #79).
    LeftHand,
    RightHand,
    /// Schließt jeden anderen Posten in der Hand aus.
    BothHands,
}

impl CarrySlot {
    pub const fn hash_tag(self) -> u64 {
        match self {
            CarrySlot::Bag => 0,
            CarrySlot::LeftHand => 1,
            CarrySlot::RightHand => 2,
            CarrySlot::BothHands => 3,
        }
    }

    pub const fn is_hand(self) -> bool {
        !matches!(self, CarrySlot::Bag)
    }
}

/// Erster Handplatz, der nicht gilt, wenn ein Agent Posten auf den Plätzen
/// `slots` trägt: doppelt belegt oder neben `BothHands`.
fn hand_conflict(slots: impl Iterator<Item = CarrySlot>) -> Option<CarrySlot> {
    let mut used: BTreeSet<CarrySlot> = BTreeSet::new();
    for slot in slots.filter(|s| s.is_hand()) {
        let both = slot == CarrySlot::BothHands || used.contains(&CarrySlot::BothHands);
        if used.contains(&slot) || (both && !used.is_empty()) {
            return Some(slot);
        }
        used.insert(slot);
    }
    None
}

/// Wo ein Posten liegt. Varianten nur anhängen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ItemLocation {
    /// Bei einer Person, auf einem Tragplatz.
    Carried { agent: AgentId, slot: CarrySlot },
    /// In einem Smart Object (Auslage, Kühlschrank).
    InObject { object: ObjectId },
    /// Lose in einem Raum, seit dem Tick `since` (Issue #79). Immer ein
    /// Stück.
    Loose {
        room: PlaceId,
        pose: LoosePose,
        since: SimTime,
    },
}

impl ItemLocation {
    pub const fn hash_tag(self) -> u64 {
        match self {
            ItemLocation::Carried { .. } => 0,
            ItemLocation::InObject { .. } => 1,
            ItemLocation::Loose { .. } => 2,
        }
    }

    /// Hier liegt nur ein einzelnes Stück: lose oder in einer Hand.
    fn is_single(self) -> bool {
        match self {
            ItemLocation::Carried { slot, .. } => slot.is_hand(),
            ItemLocation::InObject { .. } => false,
            ItemLocation::Loose { .. } => true,
        }
    }

    fn hash_into(self, h: &mut StateHasher) {
        h.write_u64(self.hash_tag());
        match self {
            ItemLocation::Carried { agent, slot } => {
                h.write_u64(u64::from(agent.raw()));
                h.write_u64(slot.hash_tag());
            }
            ItemLocation::InObject { object } => h.write_u64(u64::from(object.raw())),
            ItemLocation::Loose { room, pose, since } => {
                h.write_u64(u64::from(room.raw()));
                h.write_u64(i64::from(pose.x_cm) as u64);
                h.write_u64(i64::from(pose.y_cm) as u64);
                h.write_u64(u64::from(pose.yaw_deg));
                h.write_u64(since.ticks());
            }
        }
    }
}

/// Status eines Postens. Varianten nur anhängen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ItemStatus {
    /// Gehört seinem Eigentümer ohne offene Zahlung (Ladenbestand, gekaufte
    /// Ware).
    Owned,
    /// Aus der Auslage `display` genommen und noch nicht bezahlt. Eigentümer
    /// ist der Betrieb; gilt nur für getragene Posten.
    Unpaid { display: ObjectId },
}

impl ItemStatus {
    pub const fn hash_tag(self) -> u64 {
        match self {
            ItemStatus::Owned => 0,
            ItemStatus::Unpaid { .. } => 1,
        }
    }

    fn hash_into(self, h: &mut StateHasher) {
        h.write_u64(self.hash_tag());
        if let ItemStatus::Unpaid { display } = self {
            h.write_u64(u64::from(display.raw()));
        }
    }
}

/// Ein Posten: Menge eines Warentyps an genau einem Ort.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// Warentyp-ID aus `goods.ron`.
    pub good: String,
    /// Menge, immer mindestens 1 (ein Posten mit 0 wird entfernt).
    pub qty: u32,
    /// Haushalt oder Betrieb (Notiz 0019); `None` heißt herrenlos.
    pub owner: Option<AccountId>,
    pub status: ItemStatus,
    pub location: ItemLocation,
}

impl Item {
    /// Schlüssel, unter dem gleiche Posten in einem Objekt zusammengefasst
    /// werden.
    fn same_kind(&self, good: &str, owner: Option<&AccountId>, status: ItemStatus) -> bool {
        self.good == good && self.owner.as_ref() == owner && self.status == status
    }

    fn hash_into(&self, h: &mut StateHasher) {
        h.write_str(&self.good);
        h.write_u64(u64::from(self.qty));
        hash_owner(self.owner.as_ref(), h);
        self.status.hash_into(h);
        self.location.hash_into(h);
    }
}

fn hash_owner(owner: Option<&AccountId>, h: &mut StateHasher) {
    match owner {
        None => h.write_u64(0),
        Some(account) => {
            h.write_u64(1);
            account.hash_into(h);
        }
    }
}

// ---------------------------------------------------------------------------
// Zähler
// ---------------------------------------------------------------------------

/// Warum Ware entsteht. Nur anhängen (2.5: Lieferung, Backen; Startbestand).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CreateReason {
    /// Reserviert (Kennung 0): Bis Issue #51 füllte sich eine leere Auslage
    /// beim Nehmen selbst. Wird nicht mehr erzeugt.
    Restock,
    /// Lieferung des Großhandels an einen Betrieb (Issue #51).
    Delivery,
    /// Eigene Herstellung eines Betriebs (`ProduceGoods`, Issue #51).
    Produced,
    /// Startbestand eines Betriebs beim Bevölkern (Issue #51).
    Initial,
    /// Ausgabe der Tafel: Zufluss aus der Außenwelt direkt in die Tasche
    /// (`ReceiveGoods`, Issue #52).
    FoodBank,
    /// Ausrüstung eines Handwerkers: Werkzeug und Ersatzteil, ohne Kauf
    /// (Issue #54, Entwurf 6.5).
    Equipment,
    /// Rest eines verbrauchten Stücks (`GoodsDef::remains`, Issue #79).
    Remains,
}

impl CreateReason {
    pub const fn hash_tag(self) -> u64 {
        match self {
            CreateReason::Restock => 0,
            CreateReason::Delivery => 1,
            CreateReason::Produced => 2,
            CreateReason::Initial => 3,
            CreateReason::FoodBank => 4,
            CreateReason::Equipment => 5,
            CreateReason::Remains => 6,
        }
    }
}

/// Warum Ware das Viertel verlässt. Nur anhängen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DepartReason {
    /// Mit dem Haushalt weggezogen.
    MovingAway,
    /// Pauschaler Abgang an Laufkundschaft von außerhalb (Issue #51; #79
    /// nutzt denselben Grund).
    WalkIn,
    /// Lag in einem Möbel, das der Content nicht mehr kennt; nur beim Laden
    /// eines Speicherstands (Notiz 0051).
    ObjectRemoved,
    /// Von der Stadtreinigung geräumt (Issue #79).
    Disposal,
    /// Leergut an den Großhandel (Issue #79); entsteht erst mit dem Pfand.
    Wholesale,
}

impl DepartReason {
    pub const fn hash_tag(self) -> u64 {
        match self {
            DepartReason::MovingAway => 0,
            DepartReason::WalkIn => 1,
            DepartReason::ObjectRemoved => 2,
            DepartReason::Disposal => 3,
            DepartReason::Wholesale => 4,
        }
    }

    /// Text für Report und Monitor.
    pub const fn as_str(self) -> &'static str {
        match self {
            DepartReason::MovingAway => "Wegzug",
            DepartReason::WalkIn => "Laufkundschaft",
            DepartReason::ObjectRemoved => "Möbel entfernt",
            DepartReason::Disposal => "Entsorgung",
            DepartReason::Wholesale => "Großhandel",
        }
    }
}

/// Warum unbezahlte Ware zurück in die Auslage ging. Nur anhängen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ReturnCause {
    /// Kompensation `ReturnGoods` beim Abbruch des Tasks.
    Aborted(AbortReason),
    /// Der Agent ist weggezogen.
    AgentRemoved,
    /// Sicherheitsnetz: Ein Task endete mit unbezahlter Ware (Content-Fehler).
    TaskEnded,
}

impl ReturnCause {
    pub const fn hash_tag(self) -> u64 {
        match self {
            ReturnCause::Aborted(_) => 0,
            ReturnCause::AgentRemoved => 1,
            ReturnCause::TaskEnded => 2,
        }
    }

    fn hash_into(self, h: &mut StateHasher) {
        h.write_u64(self.hash_tag());
        if let ReturnCause::Aborted(reason) = self {
            h.write_u64(reason.hash_tag());
        }
    }

    /// Text für Report und Monitor.
    pub const fn as_str(self) -> &'static str {
        match self {
            ReturnCause::Aborted(reason) => reason.as_str(),
            ReturnCause::AgentRemoved => "Wegzug",
            ReturnCause::TaskEnded => "Task ohne Bezahlung beendet",
        }
    }
}

/// Zähler je Warentyp. Erhaltungsterme (Erzeugung, Verbrauch, Abgang) und
/// Verkaufs- und Rückgabezähler für den Report. Alles Zustand, alles im Hash;
/// Kennzahlen lesen diese Zähler, nicht den Ereignispuffer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoodsCounters {
    /// Erzeugte Stück je (Warentyp, Grund).
    pub created: BTreeMap<(String, CreateReason), u64>,
    /// Verbrauchte Stück je Warentyp.
    pub consumed: BTreeMap<String, u64>,
    /// Stück, die das Viertel verlassen haben, je (Warentyp, Grund).
    pub departed: BTreeMap<(String, DepartReason), u64>,
    /// Verkaufte Stück je (Betrieb, Warentyp). Kein Erhaltungsterm.
    pub sold: BTreeMap<(AccountId, String), u64>,
    /// Umsatz je Betrieb. Kein Erhaltungsterm.
    pub revenue: BTreeMap<AccountId, Money>,
    /// Zurückgegebene Stück je (Warentyp, Grund). Kein Erhaltungsterm.
    pub returned: BTreeMap<(String, ReturnCause), u64>,
}

impl GoodsCounters {
    fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.created.len() as u64);
        for ((good, reason), n) in &self.created {
            h.write_str(good);
            h.write_u64(reason.hash_tag());
            h.write_u64(*n);
        }
        h.write_u64(self.consumed.len() as u64);
        for (good, n) in &self.consumed {
            h.write_str(good);
            h.write_u64(*n);
        }
        h.write_u64(self.departed.len() as u64);
        for ((good, reason), n) in &self.departed {
            h.write_str(good);
            h.write_u64(reason.hash_tag());
            h.write_u64(*n);
        }
        h.write_u64(self.sold.len() as u64);
        for ((business, good), n) in &self.sold {
            business.hash_into(h);
            h.write_str(good);
            h.write_u64(*n);
        }
        h.write_u64(self.revenue.len() as u64);
        for (business, amount) in &self.revenue {
            business.hash_into(h);
            h.write_u64(amount.cents() as u64);
        }
        h.write_u64(self.returned.len() as u64);
        for ((good, cause), n) in &self.returned {
            h.write_str(good);
            cause.hash_into(h);
            h.write_u64(*n);
        }
    }

    fn add(&mut self, delta: CounterDelta) {
        for (key, n) in delta.created {
            *self.created.entry(key).or_default() += n;
        }
        for (key, n) in delta.consumed {
            *self.consumed.entry(key).or_default() += n;
        }
        for (key, n) in delta.departed {
            *self.departed.entry(key).or_default() += n;
        }
    }
}

/// Änderung der Erhaltungszähler durch einen Batch (erst bei Übernahme
/// addiert).
#[derive(Default)]
struct CounterDelta {
    created: BTreeMap<(String, CreateReason), u64>,
    consumed: BTreeMap<String, u64>,
    departed: BTreeMap<(String, DepartReason), u64>,
}

// ---------------------------------------------------------------------------
// Änderungen
// ---------------------------------------------------------------------------

/// Eine Änderung am Warenzustand. Nur anhängen.
///
/// Eine Änderung verweist nur auf Posten, die es vor dem Batch gab (oder die
/// eine frühere Änderung desselben Batches nicht entfernt hat); auf einen im
/// selben Batch erzeugten Posten verweist keine, deshalb erzeugt `Create`
/// direkt am Ziel und mit Status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemChange {
    /// `qty` Stück neu erzeugen, direkt am Ziel und mit Status.
    Create {
        good: String,
        qty: u32,
        owner: Option<AccountId>,
        status: ItemStatus,
        at: ItemLocation,
        reason: CreateReason,
    },
    /// `qty` Stück von `item` nach `to` bringen; Eigentümer und Status danach
    /// wie angegeben. `qty < item.qty` teilt ab, sonst wandert der Posten.
    Move {
        item: ItemId,
        qty: u32,
        to: ItemLocation,
        owner: Option<AccountId>,
        status: ItemStatus,
    },
    /// `qty` Stück verbrauchen.
    Consume { item: ItemId, qty: u32 },
    /// Der ganze Posten verlässt das Viertel.
    Depart { item: ItemId, reason: DepartReason },
    /// `qty` Stück von `item` verlassen das Viertel (Issue #51): `qty <
    /// item.qty` mindert den Posten, `qty == item.qty` wirkt wie `Depart`.
    /// Vergibt keine ID.
    DepartPart {
        item: ItemId,
        qty: u32,
        reason: DepartReason,
    },
}

/// Ergebnis einer übernommenen Folge von Änderungen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    /// Je Änderung die ID des Postens, an dem sie endet (neu erzeugt,
    /// abgeteilt, bewegt oder zusammengefasst); bei `Consume`, `Depart` und
    /// `DepartPart` die ID des betroffenen Postens.
    pub ids: Vec<ItemId>,
}

/// Warum eine Folge von Änderungen abgelehnt wurde. Abgelehnt heißt: nichts
/// hat sich geändert.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ItemError {
    #[error("unbekannter Posten {0}")]
    UnknownItem(ItemId),
    #[error("Menge null")]
    ZeroQuantity,
    #[error("Posten {item} hat {have} Stück, verlangt {want}")]
    NotEnough { item: ItemId, have: u32, want: u32 },
    #[error("unbezahlte Ware liegt nur bei einer Person")]
    UnpaidNotCarried,
    #[error("unbezahlte Ware gehört einem Betrieb")]
    UnpaidWithoutBusiness,
    #[error("lose und in der Hand liegt nur ein einzelnes Stück")]
    NotSingle,
    #[error("Handplatz {slot:?} von {agent} ist belegt")]
    HandOccupied { agent: AgentId, slot: CarrySlot },
}

// ---------------------------------------------------------------------------
// Ablage
// ---------------------------------------------------------------------------

/// Alle Waren im Viertel. Zustand; geht in den Hash, außer den abgeleiteten
/// Indizes.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Items {
    posts: BTreeMap<ItemId, Item>,
    /// Zuletzt vergebene ID; 0 heißt „noch keine“, die erste ID ist also 1.
    last_id: u32,
    /// Abgeleitet: Posten je Träger, je Objekt und lose je Raum.
    by_agent: BTreeMap<AgentId, BTreeSet<ItemId>>,
    by_object: BTreeMap<ObjectId, BTreeSet<ItemId>>,
    by_room: BTreeMap<PlaceId, BTreeSet<ItemId>>,
    counters: GoodsCounters,
}

impl Items {
    /// Für den Speicherstand (Notiz 0051), ohne die Indizes.
    pub(crate) fn saved(&self) -> crate::save::SavedItems {
        let Self {
            posts,
            last_id,
            by_agent: _,
            by_object: _,
            by_room: _,
            counters,
        } = self;
        crate::save::SavedItems {
            posts: posts.clone(),
            last_id: *last_id,
            counters: counters.clone(),
        }
    }

    /// Umkehrung von [`Self::saved`].
    pub(crate) fn restored(saved: crate::save::SavedItems) -> Self {
        let mut items = Self {
            last_id: saved.last_id,
            counters: saved.counters,
            ..Self::default()
        };
        for (id, item) in saved.posts {
            items.index(id, item.location);
            items.posts.insert(id, item);
        }
        items
    }

    /// Der Posten `id`, falls es ihn gibt.
    pub fn get(&self, id: ItemId) -> Option<&Item> {
        self.posts.get(&id)
    }

    /// Alle Posten nach `ItemId`.
    pub fn iter(&self) -> impl Iterator<Item = (ItemId, &Item)> {
        self.posts.iter().map(|(id, item)| (*id, item))
    }

    /// Getragene Posten des Agenten nach `ItemId`.
    pub fn carried_by(&self, agent: AgentId) -> impl Iterator<Item = (ItemId, &Item)> {
        self.indexed(self.by_agent.get(&agent))
    }

    /// Posten im Objekt nach `ItemId`.
    pub fn in_object(&self, object: ObjectId) -> impl Iterator<Item = (ItemId, &Item)> {
        self.indexed(self.by_object.get(&object))
    }

    /// Lose Gegenstände im Raum nach `ItemId`.
    pub fn loose_in(&self, room: PlaceId) -> impl Iterator<Item = (ItemId, &Item)> {
        self.indexed(self.by_room.get(&room))
    }

    /// Räume mit losen Gegenständen und deren Zahl, nach `PlaceId`.
    pub fn loose_rooms(&self) -> impl Iterator<Item = (PlaceId, usize)> {
        self.by_room.iter().map(|(room, ids)| (*room, ids.len()))
    }

    /// Unbezahlte Posten des Betriebs `business`, die der Agent trägt.
    pub fn unpaid_of<'a>(
        &'a self,
        agent: AgentId,
        business: &'a AccountId,
    ) -> impl Iterator<Item = (ItemId, &'a Item)> {
        self.carried_by(agent).filter(move |(_, item)| {
            matches!(item.status, ItemStatus::Unpaid { .. })
                && item.owner.as_ref() == Some(business)
        })
    }

    /// Zähler (Erhaltung, Verkauf, Rückgabe).
    pub fn counters(&self) -> &GoodsCounters {
        &self.counters
    }

    /// Zuletzt vergebene ID (0: noch keine).
    pub fn last_id(&self) -> u32 {
        self.last_id
    }

    /// Legt einen Posten an, ohne ihn als erzeugt zu zählen, und verletzt so
    /// absichtlich die Erhaltung. Nur für Tests der Erhaltungsprüfung
    /// (Feature `test-hooks`, wie `inject_unbalanced_booking`).
    #[cfg(feature = "test-hooks")]
    pub fn insert_unbalanced(&mut self, item: Item) -> ItemId {
        let next = self
            .last_id
            .checked_add(1)
            .expect("ItemId-Zähler erschöpft");
        self.last_id = next;
        let id = ItemId(next);
        self.index(id, item.location);
        self.posts.insert(id, item);
        id
    }

    /// Posten ohne Eigentümer, die nicht lose liegen. Zählt auch den Inhalt
    /// öffentlicher Behälter; Fehlplatziertes nennt
    /// [`loose::ownerless_misplaced`].
    #[cfg(test)]
    pub(crate) fn ownerless_count(&self) -> usize {
        self.posts
            .values()
            .filter(|i| i.owner.is_none() && !matches!(i.location, ItemLocation::Loose { .. }))
            .count()
    }

    /// `Σ Menge − (Σ erzeugt − verbraucht − Σ abgegangen)` des Warentyps über
    /// alle Orte. Ist immer 0, solange Ware nur über [`Self::apply`] entsteht
    /// und verschwindet.
    pub fn conservation_gap(&self, good: &str) -> i64 {
        let held: u64 = self
            .posts
            .values()
            .filter(|i| i.good == good)
            .map(|i| u64::from(i.qty))
            .sum();
        let c = &self.counters;
        let created: u64 = c
            .created
            .iter()
            .filter(|((g, _), _)| g == good)
            .map(|(_, n)| n)
            .sum();
        let consumed = c.consumed.get(good).copied().unwrap_or(0);
        let departed: u64 = c
            .departed
            .iter()
            .filter(|((g, _), _)| g == good)
            .map(|(_, n)| n)
            .sum();
        held as i64 - (created as i64 - consumed as i64 - departed as i64)
    }

    /// **Die einzige Stelle, die Posten ändert.** Prüft alle Änderungen der
    /// Reihe nach gegen einen Zwischenstand und übernimmt sie erst, wenn alle
    /// gelten. Eine abgelehnte Folge ändert nichts, auch nicht den
    /// ID-Zähler.
    pub fn apply(&mut self, changes: &[ItemChange]) -> Result<Applied, ItemError> {
        let staged = self.stage(changes)?;
        let ids = staged.ids.clone();
        self.commit(staged);
        debug_assert!(self.check_invariants(), "Warenzustand inkonsistent");
        Ok(Applied { ids })
    }

    /// Dieselbe Prüfung wie [`Self::apply`], ohne Übernahme (Trockenlauf vor
    /// einer Buchung).
    pub fn check(&self, changes: &[ItemChange]) -> Result<(), ItemError> {
        self.stage(changes).map(|_| ())
    }

    /// Innere Invarianten: Mengen ≥ 1, unbezahlte Ware getragen und im Besitz
    /// eines Betriebs, keine ID über dem Zähler, Indizes gleich dem Neuaufbau
    /// aus den Posten, gleiche Posten in einem Objekt zusammengefasst (außer
    /// herrenlosen), lose und in der Hand nur einzelne Stücke, kein Handplatz
    /// doppelt belegt.
    pub fn check_invariants(&self) -> bool {
        let mut by_agent: BTreeMap<AgentId, BTreeSet<ItemId>> = BTreeMap::new();
        let mut by_object: BTreeMap<ObjectId, BTreeSet<ItemId>> = BTreeMap::new();
        let mut by_room: BTreeMap<PlaceId, BTreeSet<ItemId>> = BTreeMap::new();
        let mut slots: BTreeMap<AgentId, Vec<CarrySlot>> = BTreeMap::new();
        for (&id, item) in &self.posts {
            if item.qty == 0 || id.raw() == 0 || id.raw() > self.last_id {
                return false;
            }
            if item.location.is_single() && item.qty != 1 {
                return false;
            }
            if let ItemStatus::Unpaid { .. } = item.status
                && (!matches!(item.location, ItemLocation::Carried { .. })
                    || !matches!(item.owner, Some(AccountId::Business(_))))
            {
                return false;
            }
            match item.location {
                ItemLocation::Carried { agent, slot } => {
                    by_agent.entry(agent).or_default().insert(id);
                    slots.entry(agent).or_default().push(slot);
                }
                ItemLocation::InObject { object } => {
                    let same = by_object.entry(object).or_default();
                    let merged = item.owner.is_none()
                        || same.iter().all(|other| {
                            !self.posts[other].same_kind(
                                &item.good,
                                item.owner.as_ref(),
                                item.status,
                            )
                        });
                    if !merged {
                        return false;
                    }
                    same.insert(id);
                }
                ItemLocation::Loose { room, pose, .. } => {
                    if pose.yaw_deg >= 360 {
                        return false;
                    }
                    by_room.entry(room).or_default().insert(id);
                }
            }
        }
        slots
            .values()
            .all(|slots| hand_conflict(slots.iter().copied()).is_none())
            && by_agent == self.by_agent
            && by_object == self.by_object
            && by_room == self.by_room
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(u64::from(self.last_id));
        h.write_u64(self.posts.len() as u64);
        for (id, item) in &self.posts {
            h.write_u64(u64::from(id.raw()));
            item.hash_into(h);
        }
        self.counters.hash_into(h);
    }

    /// Derselbe Bestand, aber mit den Posen aus `drops`, sofern der Gegenstand seit dem
    /// genannten Zeitpunkt liegt (`ground::BodyDrops`).
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn without_bodies(&self, drops: &BTreeMap<ItemId, (SimTime, LoosePose)>) -> Self {
        let mut all = self.clone();
        for (id, &(at, without)) in drops {
            let item = all.posts.get_mut(id);
            if let Some(ItemLocation::Loose { pose, since, .. }) = item.map(|i| &mut i.location)
                && *since == at
            {
                *pose = without;
            }
        }
        all
    }

    fn indexed<'a>(
        &'a self,
        ids: Option<&'a BTreeSet<ItemId>>,
    ) -> impl Iterator<Item = (ItemId, &'a Item)> {
        ids.into_iter()
            .flatten()
            .map(move |id| (*id, &self.posts[id]))
    }

    /// Wendet die Änderungen auf einen Zwischenstand an (nur berührte Posten
    /// werden kopiert).
    fn stage(&self, changes: &[ItemChange]) -> Result<Staged, ItemError> {
        let mut draft = Draft {
            base: self,
            touched: BTreeMap::new(),
            last_id: self.last_id,
            delta: CounterDelta::default(),
            ids: Vec::with_capacity(changes.len()),
        };
        for change in changes {
            let id = draft.change(change)?;
            draft.ids.push(id);
        }
        draft.check_hands()?;
        Ok(Staged {
            touched: draft.touched,
            last_id: draft.last_id,
            delta: draft.delta,
            ids: draft.ids,
        })
    }

    fn commit(&mut self, staged: Staged) {
        let Staged {
            touched,
            last_id,
            delta,
            ..
        } = staged;
        for (id, new) in touched {
            if let Some(old) = self.posts.remove(&id) {
                self.unindex(id, old.location);
            }
            if let Some(item) = new {
                self.index(id, item.location);
                self.posts.insert(id, item);
            }
        }
        self.last_id = last_id;
        self.counters.add(delta);
    }

    fn index(&mut self, id: ItemId, location: ItemLocation) {
        match location {
            ItemLocation::Carried { agent, .. } => {
                self.by_agent.entry(agent).or_default().insert(id);
            }
            ItemLocation::InObject { object } => {
                self.by_object.entry(object).or_default().insert(id);
            }
            ItemLocation::Loose { room, .. } => {
                self.by_room.entry(room).or_default().insert(id);
            }
        }
    }

    fn unindex(&mut self, id: ItemId, location: ItemLocation) {
        fn remove<K: Ord>(map: &mut BTreeMap<K, BTreeSet<ItemId>>, key: K, id: ItemId) {
            if let Some(set) = map.get_mut(&key) {
                set.remove(&id);
                if set.is_empty() {
                    map.remove(&key);
                }
            }
        }
        match location {
            ItemLocation::Carried { agent, .. } => remove(&mut self.by_agent, agent, id),
            ItemLocation::InObject { object } => remove(&mut self.by_object, object, id),
            ItemLocation::Loose { room, .. } => remove(&mut self.by_room, room, id),
        }
    }

    /// Verkauf zählen (erfolgreiches `PayForGoods`): Stück je Warentyp und
    /// Umsatz des Betriebs `business`. Kein Erhaltungsterm.
    pub(crate) fn record_sale(
        &mut self,
        business: &AccountId,
        goods: &[(String, u32)],
        amount: Money,
    ) {
        for (good, qty) in goods {
            *self
                .counters
                .sold
                .entry((business.clone(), good.clone()))
                .or_default() += u64::from(*qty);
        }
        *self.counters.revenue.entry(business.clone()).or_default() += amount;
    }

    /// Rückgabe zählen (`returned[(good, cause)]`). Kein Erhaltungsterm.
    pub(crate) fn record_return(&mut self, good: &str, cause: ReturnCause, qty: u32) {
        *self
            .counters
            .returned
            .entry((good.to_owned(), cause))
            .or_default() += u64::from(qty);
    }

    /// Zugriff auf Zähler und ID-Zähler für Tests (Hash-Test).
    #[cfg(test)]
    pub(crate) fn raw_mut(&mut self) -> (&mut u32, &mut GoodsCounters) {
        (&mut self.last_id, &mut self.counters)
    }
}

/// Geprüfter Batch, bereit zur Übernahme: berührte Posten (`None` =
/// entfernt), neuer ID-Zähler, Zähleränderungen, Ergebnis-IDs.
struct Staged {
    touched: BTreeMap<ItemId, Option<Item>>,
    last_id: u32,
    delta: CounterDelta,
    ids: Vec<ItemId>,
}

/// Zwischenstand eines Batches über dem unveränderten Zustand `base`.
struct Draft<'a> {
    base: &'a Items,
    touched: BTreeMap<ItemId, Option<Item>>,
    last_id: u32,
    delta: CounterDelta,
    ids: Vec<ItemId>,
}

impl Draft<'_> {
    fn get(&self, id: ItemId) -> Option<&Item> {
        match self.touched.get(&id) {
            Some(item) => item.as_ref(),
            None => self.base.posts.get(&id),
        }
    }

    fn set(&mut self, id: ItemId, item: Option<Item>) {
        self.touched.insert(id, item);
    }

    /// Nächste ID. Bricht ab, bevor der Zähler den für die Schätzung
    /// reservierten Wert erreicht.
    fn alloc(&mut self) -> ItemId {
        let next = self
            .last_id
            .checked_add(1)
            .filter(|n| *n != ItemId::ESTIMATED.raw())
            .expect("ItemId-Zähler erschöpft: u32::MAX ist für die Schätzung reserviert");
        self.last_id = next;
        ItemId(next)
    }

    /// Handplätze am Ende des Batches: Nur der Endzustand zählt, damit
    /// „verbrauchen, dann den Rest an denselben Platz“ in einem Batch geht.
    /// Prüft nur Agenten, denen der Batch etwas in die Hand gibt.
    fn check_hands(&self) -> Result<(), ItemError> {
        let carrier = |id: &ItemId| match self.get(*id)?.location {
            ItemLocation::Carried { agent, slot } => Some((agent, slot)),
            _ => None,
        };
        let agents: BTreeSet<AgentId> = self
            .touched
            .keys()
            .filter_map(carrier)
            .filter(|(_, slot)| slot.is_hand())
            .map(|(agent, _)| agent)
            .collect();
        for agent in agents {
            let before = self.base.by_agent.get(&agent).into_iter().flatten();
            let ids: BTreeSet<&ItemId> = before.chain(self.touched.keys()).collect();
            let slots = ids
                .into_iter()
                .filter_map(carrier)
                .filter(|(a, _)| *a == agent)
                .map(|(_, slot)| slot);
            if let Some(slot) = hand_conflict(slots) {
                return Err(ItemError::HandOccupied { agent, slot });
            }
        }
        Ok(())
    }

    /// Gleicher Posten (Warentyp, Eigentümer, Status) im Objekt, ohne
    /// `exclude`; bei mehreren der mit der kleinsten ID. Herrenlose Posten
    /// haben keinen: Der Inhalt öffentlicher Behälter bleibt so je Stück mit
    /// fester ID nehmbar.
    fn partner(
        &self,
        object: ObjectId,
        good: &str,
        owner: Option<&AccountId>,
        status: ItemStatus,
        exclude: Option<ItemId>,
    ) -> Option<ItemId> {
        owner?;
        let indexed = self.base.by_object.get(&object).into_iter().flatten();
        indexed
            .chain(self.touched.keys())
            .copied()
            .filter(|id| Some(*id) != exclude)
            .filter(|id| {
                self.get(*id).is_some_and(|item| {
                    item.location == ItemLocation::InObject { object }
                        && item.same_kind(good, owner, status)
                })
            })
            .min()
    }

    fn change(&mut self, change: &ItemChange) -> Result<ItemId, ItemError> {
        match change {
            ItemChange::Create {
                good,
                qty,
                owner,
                status,
                at,
                reason,
            } => {
                check_target(*qty, owner.as_ref(), *status, *at)?;
                *self
                    .delta
                    .created
                    .entry((good.clone(), *reason))
                    .or_default() += u64::from(*qty);
                if let ItemLocation::InObject { object } = *at
                    && let Some(p) = self.partner(object, good, owner.as_ref(), *status, None)
                {
                    let mut merged = self.get(p).cloned().expect("Partner existiert");
                    merged.qty += qty;
                    self.set(p, Some(merged));
                    return Ok(p);
                }
                let id = self.alloc();
                self.set(
                    id,
                    Some(Item {
                        good: good.clone(),
                        qty: *qty,
                        owner: owner.clone(),
                        status: *status,
                        location: *at,
                    }),
                );
                Ok(id)
            }
            ItemChange::Move {
                item,
                qty,
                to,
                owner,
                status,
            } => {
                let src = self.existing(*item, *qty)?.clone();
                check_target(*qty, owner.as_ref(), *status, *to)?;
                let moved = Item {
                    good: src.good.clone(),
                    qty: *qty,
                    owner: owner.clone(),
                    status: *status,
                    location: *to,
                };
                let whole = *qty == src.qty;
                // Wandert nur ein Teil, bleibt der Rest am alten Ort und ist
                // dort selbst ein möglicher Partner: Ein Teil zurück an den
                // eigenen Ort ändert dann nichts und vergibt keine ID.
                let exclude = whole.then_some(*item);
                let partner = match *to {
                    ItemLocation::InObject { object } => {
                        self.partner(object, &src.good, owner.as_ref(), *status, exclude)
                    }
                    // Getragene Posten werden nie zusammengefasst: Ein
                    // Binding auf die ID bleibt gültig. Lose auch nicht.
                    ItemLocation::Carried { .. } | ItemLocation::Loose { .. } => None,
                };
                if !whole {
                    let mut rest = src;
                    rest.qty -= qty;
                    self.set(*item, Some(rest));
                }
                match (whole, partner) {
                    (true, None) => {
                        self.set(*item, Some(moved));
                        Ok(*item)
                    }
                    (true, Some(p)) => {
                        let mut merged = moved;
                        merged.qty += self.get(p).expect("Partner existiert").qty;
                        let (keep, drop) = if p < *item { (p, *item) } else { (*item, p) };
                        self.set(drop, None);
                        self.set(keep, Some(merged));
                        Ok(keep)
                    }
                    (false, Some(p)) => {
                        let mut merged = self.get(p).cloned().expect("Partner existiert");
                        merged.qty += qty;
                        self.set(p, Some(merged));
                        Ok(p)
                    }
                    (false, None) => {
                        let id = self.alloc();
                        self.set(id, Some(moved));
                        Ok(id)
                    }
                }
            }
            ItemChange::Consume { item, qty } => {
                let mut src = self.existing(*item, *qty)?.clone();
                *self.delta.consumed.entry(src.good.clone()).or_default() += u64::from(*qty);
                src.qty -= qty;
                self.set(*item, (src.qty > 0).then_some(src));
                Ok(*item)
            }
            ItemChange::Depart { item, reason } => {
                let src = self.get(*item).ok_or(ItemError::UnknownItem(*item))?;
                let key = (src.good.clone(), *reason);
                let qty = u64::from(src.qty);
                *self.delta.departed.entry(key).or_default() += qty;
                self.set(*item, None);
                Ok(*item)
            }
            ItemChange::DepartPart { item, qty, reason } => {
                let mut src = self.existing(*item, *qty)?.clone();
                *self
                    .delta
                    .departed
                    .entry((src.good.clone(), *reason))
                    .or_default() += u64::from(*qty);
                src.qty -= qty;
                self.set(*item, (src.qty > 0).then_some(src));
                Ok(*item)
            }
        }
    }

    /// Der Posten `item` mit mindestens `qty` (> 0) Stück.
    fn existing(&self, item: ItemId, qty: u32) -> Result<&Item, ItemError> {
        if qty == 0 {
            return Err(ItemError::ZeroQuantity);
        }
        let src = self.get(item).ok_or(ItemError::UnknownItem(item))?;
        if src.qty < qty {
            return Err(ItemError::NotEnough {
                item,
                have: src.qty,
                want: qty,
            });
        }
        Ok(src)
    }
}

/// Menge > 0; unbezahlte Ware nur getragen und im Besitz eines Betriebs;
/// lose und in der Hand nur einzelne Stücke.
fn check_target(
    qty: u32,
    owner: Option<&AccountId>,
    status: ItemStatus,
    at: ItemLocation,
) -> Result<(), ItemError> {
    if qty == 0 {
        return Err(ItemError::ZeroQuantity);
    }
    if let ItemStatus::Unpaid { .. } = status {
        if !matches!(at, ItemLocation::Carried { .. }) {
            return Err(ItemError::UnpaidNotCarried);
        }
        if !matches!(owner, Some(AccountId::Business(_))) {
            return Err(ItemError::UnpaidWithoutBusiness);
        }
    }
    if at.is_single() && qty != 1 {
        return Err(ItemError::NotSingle);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Katalog und Regeln (aus dem Content, nicht im Hash)
// ---------------------------------------------------------------------------

/// Warentypen aus `goods.ron`, nach ID. Aus dem Content abgeleitet, nicht im
/// Hash.
#[derive(Resource, Clone, Debug, Default)]
pub struct GoodsCatalog {
    pub goods: BTreeMap<String, GoodsDef>,
}

impl GoodsCatalog {
    pub fn from_registry(registry: &Registry) -> Self {
        Self {
            goods: registry.goods.clone(),
        }
    }

    /// Größe des Warentyps; `None` für Portionsware und unbekannte Typen.
    pub fn size(&self, good: &str) -> Option<ItemSize> {
        self.goods.get(good)?.size
    }

    /// Hat der Warentyp den Tag `tag`?
    pub(crate) fn has_tag(&self, good: &str, tag: &str) -> bool {
        self.goods
            .get(good)
            .is_some_and(|g| g.tags.iter().any(|t| t == tag))
    }

    /// Pfand je Stück (Issue #79): das eigene, sonst das des Rests, sonst null.
    pub fn unit_deposit(&self, good: &str) -> Money {
        city_content::unit_deposit(&self.goods, good)
    }
}

/// Abschnitt `goods` aus `balance.ron` (wie `QueueRules`).
#[derive(Resource, Clone, Copy, Debug)]
pub struct GoodsRules(pub GoodsBalance);

impl GoodsRules {
    pub fn from_registry(registry: &Registry) -> Self {
        Self(registry.balance.goods)
    }
}

// ---------------------------------------------------------------------------
// Vertrag mit Warensicht (Entwurf 1.4, 3.2)
// ---------------------------------------------------------------------------

/// Ware, wie der Vertrag sie sieht: echt aus [`Items`] oder in der Schätzung
/// erwartet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldGoods {
    /// `None` für erwartete Ware (Schätzung) und für Ware, die erst der Plan
    /// nimmt; die ID entsteht in [`Items::apply`].
    pub item: Option<ItemId>,
    pub good: String,
    pub qty: u32,
    pub owner: Option<AccountId>,
    pub status: ItemStatus,
    /// Tragplatz; `None` nur bei Bestand im Objekt.
    pub slot: Option<CarrySlot>,
    /// Gehört zum laufenden Task (in der Welt: ein Waren-Binding im Rahmen
    /// des Aufrufers; in der Schätzung jeder erwartete Posten).
    /// `ConsumeTag` nimmt solche Posten zuerst.
    pub from_task: bool,
}

impl HeldGoods {
    fn of(id: ItemId, item: &Item, from_task: bool) -> Self {
        Self {
            item: Some(id),
            good: item.good.clone(),
            qty: item.qty,
            owner: item.owner.clone(),
            status: item.status,
            slot: match item.location {
                ItemLocation::Carried { slot, .. } => Some(slot),
                ItemLocation::InObject { .. } | ItemLocation::Loose { .. } => None,
            },
            from_task,
        }
    }

    /// Eigene Ware: Eigentümer ist die Haushaltskasse des Akteurs. Ohne
    /// Haushalt ist keine Ware eigen, auch keine herrenlose.
    pub(crate) fn is_own(&self, household: Option<&AccountId>) -> bool {
        matches!((self.owner.as_ref(), household), (Some(o), Some(h)) if o == h)
    }

    /// Unbezahlte Ware des Betriebs `business`.
    fn is_unpaid_of(&self, business: Option<&AccountId>) -> bool {
        matches!(self.status, ItemStatus::Unpaid { .. })
            && business.is_some_and(|b| self.owner.as_ref() == Some(b))
    }

    /// Trägt der Posten den Tag `tag` (Tags des Warentyps oder vom Status
    /// abgeleitet)? `unpaid_goods`: unbezahlte Ware des Objekt-Betriebs;
    /// `paid_goods`: eigene bezahlte Ware; ein Content-Tag: eigene bezahlte
    /// Ware dieses Typs.
    fn has_tag(
        &self,
        tag: &str,
        household: Option<&AccountId>,
        business: Option<&AccountId>,
        catalog: &GoodsCatalog,
    ) -> bool {
        if tag == UNPAID_GOODS_TAG {
            return self.is_unpaid_of(business);
        }
        let own_paid = self.status == ItemStatus::Owned && self.is_own(household);
        if tag == PAID_GOODS_TAG {
            return own_paid;
        }
        own_paid
            && catalog
                .goods
                .get(&self.good)
                .is_some_and(|g| g.tags.iter().any(|t| t == tag))
    }
}

/// Was der Vertrag über den Akteur wissen muss (Entwurf 3.2). In der Welt
/// aus `Ledger` und [`Items`] gebaut ([`ActorInWorld`]), in der Schätzung aus
/// der Sicht der Bewertung.
#[derive(Clone, Copy, Debug)]
pub struct ActorGoods<'a> {
    pub agent: AgentId,
    /// Haushaltskasse (Eigentümer eigener Ware), `None` ohne Haushalt.
    pub household: Option<&'a AccountId>,
    /// Kassenstand der Haushaltskasse, `None` ohne Kasse.
    pub balance: Option<Money>,
    /// Getragene Ware (echt oder erwartet).
    pub held: &'a [HeldGoods],
    /// Tragkapazität (Issue #79).
    pub capacity: CarryCapacity,
    /// Mitglieder des Haushalts (mindestens 1 mit Haushalt, sonst 0; Issue
    /// #52).
    pub members: u32,
    /// Fehlmenge im Vorrat des Haushalts bis zum Ziel der aktiven
    /// Haushaltsaufgabe, 0 ohne Haushalt oder ohne aktive Aufgabe (Issue
    /// #52). Begrenzt `TakeGoodsForPantry`; bis zur
    /// Verteilung der Aufgaben überall 0.
    pub pantry_need: u32,
    /// Portionen, die ihm die Tafel höchstens gibt (`ReceiveGoods`, Notiz 0070).
    pub food_bank_need: u32,
    /// Hat der Haushalt eine Wohnung (`Housed`)? `None` ohne Haushalt.
    pub housed: Option<bool>,
    /// Rechte am Objekt (Issue #54).
    pub rights: ActorRights,
    /// IDs der laufenden Status-Effekte (`HasStatus`, Issue #57).
    pub statuses: &'a [String],
}

/// Rechte des Akteurs am Objekt (Issue #54, Entwurf 1.7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActorRights {
    /// Objekt des eigenen Auftrags (Assigned oder Underway). `Assigned`
    /// läuft mit dem Arbeitsblock ab; außerhalb der Schicht gibt es also
    /// keine Rechte aus einem Auftrag.
    pub commission: Option<ObjectId>,
    /// Schritte der Gelegenheitsjobs (Issue #170), nur beim Spieler.
    pub gigs: GigRights,
    /// Schritte nach einer Räumung (Issue #171), nur beim Spieler.
    pub lodging: LodgingRights,
    /// Was er im eigenen Haus selbst repariert (Notiz 0097), nur beim Spieler.
    pub own_repair: Option<ObjectId>,
}

impl ActorRights {
    /// Aus dem eigenen Auftrag des Agenten (`craft::commission_of`).
    pub(crate) fn of(world: &World, agent: AgentId) -> Self {
        Self {
            commission: crate::craft::commission_of(world, agent),
            gigs: crate::player::gig::rights(world, agent),
            lodging: crate::player::lodging::rights(world, agent),
            own_repair: crate::player::estate::repair::own_object(world, agent),
        }
    }

    /// `MayModify`: beauftragter Handwerker am Objekt oder sein Eigentümer, der es sich
    /// vorgenommen hat.
    pub fn may_modify(&self, object: ObjectId) -> bool {
        [self.commission, self.own_repair].contains(&Some(object))
    }
}

impl ActorGoods<'_> {
    /// Ohne Waren und Haushalt, nur der Kassenstand. **Nur in Tests**: Ein
    /// Produktionsaufrufer mit leerer Tasche ließe `ConsumeTag` und
    /// `StoreGoods` in der Ausführung scheitern, während die Schätzung den
    /// Task für gültig hält.
    #[cfg(test)]
    pub fn money_only(agent: AgentId, balance: Option<Money>) -> ActorGoods<'static> {
        ActorGoods {
            agent,
            household: None,
            balance,
            held: &[],
            capacity: CarryCapacity { bag_volume: 6 },
            members: 0,
            pantry_need: 0,
            food_bank_need: 0,
            housed: None,
            rights: ActorRights::default(),
            statuses: &[],
        }
    }
}

/// Was der Vertrag über das Objekt wissen muss.
#[derive(Clone, Copy, Debug)]
pub struct ObjectGoods<'a> {
    pub object: ObjectId,
    /// Betrieb des Objekt-Orts (`AccountDirectory`), `None` außerhalb von
    /// Betrieben.
    pub business: Option<&'a AccountId>,
    /// Ware im Objekt, nach `ItemId`.
    pub stock: &'a [HeldGoods],
    /// Produktionssicht (Issue #51): nur für eine Interaktion mit
    /// `ProduceGoods` an einem Objekt eines Betriebs mit Betriebsdefinition.
    pub production: Option<&'a ProductionView>,
    /// Behälter des Objekts; nur für eine Interaktion mit `ReturnDeposit`.
    pub container: Option<&'a ContainerDef>,
    /// Sperren auf dem Bestand; nur für eine Interaktion mit `CollectDeposit`.
    pub locks: Option<Locks<'a>>,
}

/// Was `ProduceGoods` über den Betrieb des Objekts wissen muss (Entwurf
/// 3.1), gebaut in [`ObjectInWorld::of`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductionView {
    /// Der herstellende Betrieb; er zahlt die Zutaten.
    pub business: AccountId,
    /// Je Ware der Fehlbestand (`business::business_shortfall`, ohne
    /// offene Bestellungen).
    pub shortfall: BTreeMap<String, u32>,
    /// Je Ware die Auslagen mit ihrem Bestand, nach `ObjectId`.
    pub displays: BTreeMap<String, Vec<(ObjectId, u32)>>,
}

/// Plan der Waren-Effekte einer Interaktion für den zahlenden Akteur.
/// Vertrag, Abschluss und Schätzung rechnen mit demselben Plan.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GoodsPlan {
    /// Änderungen am Warenzustand; nur für Posten mit bekannter ID (in der
    /// Schätzung entsteht für erwartete Ware keine Änderung) und für
    /// Erzeugungen (`ProduceGoods`, `ReceiveGoods`, Reste). Nie aus einer
    /// Schätzung an [`Items::check`] oder [`Items::apply`] geben.
    pub changes: Vec<ItemChange>,
    /// Betrag an den Betrieb mit Pfand (`PayForGoods`), sonst 0.
    pub price: Money,
    /// Pfand, das in `price` enthalten ist (Issue #79).
    pub deposit: Money,
    /// Bedürfnisgewinne des verbrauchten Postens (`ConsumeTag`).
    pub gains: BTreeMap<String, i32>,
    /// Gläser Alkohol im verbrauchten Posten (Notiz 0107).
    pub alcohol: u32,
    /// Sicht des Akteurs nach dem Plan.
    pub held_after: Vec<HeldGoods>,
    /// Index in `changes`, dessen Ergebnis-ID ein `bind` bekommt
    /// (`TakeGoods`, `TakeOwnGoods`, `TakeGoodsForPantry`, `ReceiveGoods`).
    pub bind_change: Option<usize>,
    /// Die Posten, die `PayForGoods` bezahlt, so wie sie vorher waren.
    pub paid: Vec<HeldGoods>,
    /// `PayForGoods`: zahlende Haushaltskasse und Betrieb (Empfänger von
    /// `price`).
    pub payment: Option<(AccountId, AccountId)>,
    /// `ProduceGoods` (Issue #51): Zutaten zum Einkaufspreis, gezahlt vom
    /// herstellenden Betrieb an den Großhandel.
    pub production_cost: Money,
    /// Die Interaktion hat `ProduceGoods`.
    pub produce_requested: bool,
    /// Erzeugte Stück je Ware.
    pub produced: BTreeMap<String, u32>,
    /// Herstellender Betrieb, wenn etwas erzeugt wird.
    pub producer: Option<AccountId>,
    /// Zurückgegebenes Leergut (`ReturnDeposit`, Issue #79), so wie es vorher
    /// beim Akteur lag; `qty` ist die angenommene Menge.
    pub returned: Vec<HeldGoods>,
    /// `ReturnDeposit`: zahlender Betrieb, Haushaltskasse und Pfand.
    pub payout: Option<(AccountId, AccountId, Money)>,
    /// Genommenes Leergut (`CollectDeposit`, Issue #79), so wie es vorher lag;
    /// `qty` ist die genommene Menge.
    pub collected: Vec<HeldGoods>,
}

/// Stück über alle Posten.
pub(crate) fn units(held: &[HeldGoods]) -> u32 {
    held.iter().map(|h| h.qty).sum()
}

/// Warum der Waren-Plan einer Interaktion nicht aufgeht.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum GoodsError {
    #[error("unbekannter Warentyp `{0}`")]
    UnknownGood(String),
    #[error("Objekt gehört zu keinem Betrieb")]
    NoBusiness,
    #[error("Akteur hat keine Haushaltskasse")]
    NoHousehold,
    #[error("`{good}` ist nicht vorrätig")]
    OutOfStock { good: String },
    #[error("keine unbezahlte Ware dieses Betriebs")]
    NothingToPay,
    #[error("keine eigene Ware mit Tag `{tag}`")]
    NothingOwned { tag: String },
    /// `ProduceGoods` erzeugte nichts: Der Bestand ist am Ziel (Issue #51).
    #[error("`{good}` ist am Zielbestand")]
    StockFull { good: String },
    /// Der Haushalt ist nicht tafelberechtigt (Issue #52; Grund für die
    /// Verteilung der Haushaltsaufgaben, der Vertrag meldet die Bedingung).
    #[error("Haushalt ist nicht tafelberechtigt")]
    NotEligible,
    /// Der Vorrat des Haushalts braucht nichts (`pantry_need == 0`, Issue
    /// #52).
    #[error("der Vorrat braucht nichts")]
    NothingNeeded,
    /// Die Haushaltskasse reicht nicht für ein Stück (Issue #52).
    #[error("Kasse reicht nicht für ein Stück `{good}`")]
    CannotAfford { good: String },
    /// Weder Tasche noch Hände fassen das Stück (Issue #79).
    #[error("kein Platz zum Tragen für `{good}`")]
    NoCarrySpace { good: String },
    // Gegenstands-Interaktionen (Issue #79, `item_actions::plan_item`).
    /// Unbezahlte Ware lässt sich nur umlagern; zurück geht sie über
    /// `ReturnGoods`.
    #[error("`{good}` ist unbezahlt")]
    Locked { good: String },
    #[error("`{good}` gehört jemand anderem")]
    NotOwned { good: String },
    /// Aufheben: weder lose in diesem Raum noch in einem öffentlichen
    /// Behälter.
    #[error("`{good}` liegt hier nicht zum Aufheben")]
    NotLoose { good: String },
    #[error("`{good}` wird nicht getragen")]
    NotCarried { good: String },
    /// Portionsware (ohne `size`) gibt es nicht als einzelnen Gegenstand.
    #[error("`{good}` ist kein einzelner Gegenstand")]
    NoSize { good: String },
    /// Ort ohne Grundriss (Außenwelt).
    #[error("hier lässt sich nichts ablegen")]
    NoFloor,
    #[error("hier liegt schon zu viel")]
    PlaceFull,
    #[error("der Behälter nimmt `{good}` nicht an")]
    ContainerRejects { good: String },
    #[error("der Behälter ist voll")]
    ContainerFull,
    /// Kein Stück des Leerguts passt mehr in den Pfandautomaten.
    #[error("Automat voll")]
    MachineFull,
    #[error("`{good}` lässt sich nicht verzehren")]
    NotConsumable { good: String },
    #[error("der Gegenstand ist nicht mehr da")]
    ItemGone,
    /// Nichts Herrenloses mit Pfand da, das nicht schon jemand nimmt.
    #[error("kein Pfand darin")]
    NothingToCollect,
}

/// Hat die Interaktion Waren-Effekte (`TakeGoods`, `PayForGoods`,
/// `StoreGoods`, `ConsumeTag`, `ProduceGoods`, `TakeOwnGoods`,
/// `TakeGoodsForPantry`, `ReceiveGoods`, `ReturnDeposit`, `CollectDeposit` oder die Kiste
/// eines Gelegenheitsjobs)?
/// `ProduceGoods` steht hier, aber nicht in [`moves_goods`]: Backen bleibt impliziter Kandidat
/// (Entwurf #51, 3.1, B1).
pub(crate) fn has_goods_effects(interaction: &Interaction) -> bool {
    interaction.effects.iter().any(|e| {
        matches!(
            e,
            Effect::TakeGoods(_)
                | Effect::PayForGoods
                | Effect::StoreGoods(_)
                | Effect::ConsumeTag(_)
                | Effect::ProduceGoods { .. }
                | Effect::TakeOwnGoods(_)
                | Effect::TakeGoodsForPantry { .. }
                | Effect::ReceiveGoods { .. }
                | Effect::ReturnDeposit
                | Effect::CollectDeposit { .. }
                | Effect::Gig(GigStep::PickUp | GigStep::Drop)
        )
    })
}

/// Startprüfung der Herstellung (Entwurf #51, 3.1, K1): `StockFull` mit der
/// ersten Ware nach Content-Reihenfolge, wenn die Interaktion
/// `ProduceGoods` hat, das Objekt eine Produktionssicht hat und der Plan
/// nichts erzeugt. Nur an den Startstellen (Vertrag, Schätzung), nie im
/// Abschluss: Dort erzeugt ein voller Bestand nichts und bucht nichts.
pub(crate) fn production_blocked(
    interaction: &Interaction,
    object: &ObjectGoods<'_>,
    plan: &GoodsPlan,
) -> Result<(), GoodsError> {
    if object.production.is_none() || !plan.produced.is_empty() {
        return Ok(());
    }
    match interaction.effects.iter().find_map(|e| match e {
        Effect::ProduceGoods { good, .. } => Some(good),
        _ => None,
    }) {
        Some(good) => Err(GoodsError::StockFull { good: good.clone() }),
        None => Ok(()),
    }
}

/// Braucht der Vertrag der Interaktion eine Warensicht (Waren-Effekte oder
/// die Bedingungen `InventoryHasTag`/`MoneyCoversGoods`)?
pub(crate) fn needs_goods_view(interaction: &Interaction) -> bool {
    has_goods_effects(interaction)
        || interaction.conditions.iter().any(|c| {
            matches!(
                c,
                Condition::InventoryHasTag(_) | Condition::MoneyCoversGoods
            )
        })
}

/// Wechselt die Interaktion Ware zwischen Betrieb, Person und Objekt
/// (`TakeGoods`, `PayForGoods`, `StoreGoods`, `TakeOwnGoods`,
/// `TakeGoodsForPantry`, `ReceiveGoods`, `ReturnDeposit`, `CollectDeposit`; ohne
/// den Verzehr)? Solche Interaktionen sind keine impliziten Kandidaten (Entwurf 3.4): Unbezahlte
/// Ware entsteht nur in Tasks, die sie mit `ReturnGoods` absichern.
pub(crate) fn moves_goods(interaction: &Interaction) -> bool {
    interaction.effects.iter().any(|e| {
        matches!(
            e,
            Effect::TakeGoods(_)
                | Effect::PayForGoods
                | Effect::StoreGoods(_)
                | Effect::TakeOwnGoods(_)
                | Effect::TakeGoodsForPantry { .. }
                | Effect::ReceiveGoods { .. }
                | Effect::ReturnDeposit
                | Effect::CollectDeposit { .. }
                | Effect::Gig(GigStep::PickUp | GigStep::Drop)
        )
    })
}

/// Zusätzliche Dauer für das Leergut, das der Plan zurückgibt oder nimmt
/// (`Interaction::per_item`). Start, Schätzung und Anzeige rechnen damit.
pub(crate) fn extra_ticks(interaction: &Interaction, plan: &GoodsPlan) -> u64 {
    let moved = plan.returned.iter().chain(&plan.collected);
    let pieces: u64 = moved.map(|h| u64::from(h.qty)).sum();
    interaction
        .per_item
        .map_or(0, |each| each.to_ticks().saturating_mul(pieces))
}

/// Werbung einer Interaktion mit den Gewinnen ihres Waren-Plans
/// (`ConsumeTag`, Entwurf 3.4): `advertises` plus `plan.gains`. Bewertung und
/// Anlass (`has_occasion`) lesen dieselbe Werbung.
pub(crate) fn advertised_with<'a>(
    interaction: &'a Interaction,
    plan: &GoodsPlan,
) -> Cow<'a, BTreeMap<String, i32>> {
    if plan.gains.is_empty() {
        return Cow::Borrowed(&interaction.advertises);
    }
    let mut advertises = interaction.advertises.clone();
    for (need, gain) in &plan.gains {
        *advertises.entry(need.clone()).or_default() += gain;
    }
    Cow::Owned(advertises)
}

/// Preis je Stück ohne Pfand: der Umsatz des Betriebs.
pub(crate) fn net_price(catalog: &GoodsCatalog, good: &str) -> Result<Money, GoodsError> {
    catalog
        .goods
        .get(good)
        .map(|g| g.price)
        .ok_or_else(|| GoodsError::UnknownGood(good.to_owned()))
}

/// Preis je Stück mit Pfand: was die Kasse verlangt. Deckung, Buchung und
/// Anzeige rechnen damit.
pub(crate) fn gross_price(catalog: &GoodsCatalog, good: &str) -> Result<Money, GoodsError> {
    Ok(net_price(catalog, good)? + catalog.unit_deposit(good))
}

/// Ganze Stück zum Preis `price`, die die Kasse `balance` deckt (0 ohne
/// Kasse oder bei negativem Stand; ohne Preis unbegrenzt).
fn affordable(balance: Option<Money>, price: Money) -> u32 {
    let Some(balance) = balance.filter(|b| b.is_positive()) else {
        return 0;
    };
    if !price.is_positive() {
        return u32::MAX;
    }
    u32::try_from(balance.cents() / price.cents()).unwrap_or(u32::MAX)
}

/// Preis von `qty` Stück mit Pfand.
pub(crate) fn price_of(catalog: &GoodsCatalog, good: &str, qty: u32) -> Result<Money, GoodsError> {
    Ok(Money::from_cents(
        gross_price(catalog, good)?.cents() * i64::from(qty),
    ))
}

/// `InventoryHasTag(tag)` für den zahlenden Akteur: Trägt er einen Posten mit
/// diesem (abgeleiteten) Tag?
pub(crate) fn inventory_has_tag(
    actor: &ActorGoods<'_>,
    object: &ObjectGoods<'_>,
    tag: &str,
    catalog: &GoodsCatalog,
) -> bool {
    actor
        .held
        .iter()
        .any(|h| h.has_tag(tag, actor.household, object.business, catalog))
}

/// Preis mit Pfand der getragenen unbezahlten Ware des Objekt-Betriebs
/// (Grundlage von `MoneyCoversGoods` und `PayForGoods`). Unbekannte Warentypen zählen nicht;
/// sie scheitern im Plan.
pub(crate) fn unpaid_price(
    actor: &ActorGoods<'_>,
    object: &ObjectGoods<'_>,
    catalog: &GoodsCatalog,
) -> Money {
    actor
        .held
        .iter()
        .filter(|h| h.is_unpaid_of(object.business))
        .filter_map(|h| price_of(catalog, &h.good, h.qty).ok())
        .sum()
}

/// Plan der Waren-Effekte einer Interaktion für den zahlenden Akteur
/// (Entwurf 1.4). Die Effekte wirken in ihrer Reihenfolge; jeder sieht die
/// Tasche nach dem vorigen. Rein: ändert nichts.
pub(crate) fn plan_effects(
    interaction: &Interaction,
    actor: &ActorGoods<'_>,
    object: &ObjectGoods<'_>,
    catalog: &GoodsCatalog,
) -> Result<GoodsPlan, GoodsError> {
    let carried = |slot| ItemLocation::Carried {
        agent: actor.agent,
        slot,
    };
    // Platz für ein weiteres Stück neben der Ware `held`.
    let slot_for = |held: &[HeldGoods], good: &str| {
        carry::choose_slot(held, catalog.size(good), actor.capacity, catalog).ok_or_else(|| {
            GoodsError::NoCarrySpace {
                good: good.to_owned(),
            }
        })
    };
    let no_crate = || GoodsError::NothingOwned {
        tag: GIG_CRATE_TAG.to_owned(),
    };
    let mut plan = GoodsPlan {
        held_after: actor.held.to_vec(),
        ..GoodsPlan::default()
    };
    // Bestand im Objekt nach den bisherigen Effekten (Entnahmen, Verzehr).
    let mut stock: Vec<HeldGoods> = object.stock.to_vec();
    for effect in &interaction.effects {
        match effect {
            Effect::TakeGoods(good) => {
                net_price(catalog, good)?;
                let business = object.business.ok_or(GoodsError::NoBusiness)?;
                let unpaid = ItemStatus::Unpaid {
                    display: object.object,
                };
                // Bestand mit der kleinsten ID (der Bestand ist nach ID
                // sortiert).
                let from_stock = stock.iter_mut().find(|s| {
                    s.good == *good
                        && s.owner.as_ref() == Some(business)
                        && s.status == ItemStatus::Owned
                        && s.qty > 0
                });
                let s = from_stock.ok_or_else(|| GoodsError::OutOfStock { good: good.clone() })?;
                let slot = slot_for(&plan.held_after, good)?;
                s.qty -= 1;
                if let Some(item) = s.item {
                    plan.bind_change = Some(plan.changes.len());
                    plan.changes.push(ItemChange::Move {
                        item,
                        qty: 1,
                        to: carried(slot),
                        owner: Some(business.clone()),
                        status: unpaid,
                    });
                }
                stock.retain(|s| s.qty > 0);
                plan.held_after.push(HeldGoods {
                    item: None,
                    good: good.clone(),
                    qty: 1,
                    owner: Some(business.clone()),
                    status: unpaid,
                    slot: Some(slot),
                    from_task: true,
                });
            }
            Effect::PayForGoods => {
                let household = actor.household.ok_or(GoodsError::NoHousehold)?;
                let business = object.business.ok_or(GoodsError::NoBusiness)?;
                let mut any = false;
                for h in plan
                    .held_after
                    .iter_mut()
                    .filter(|h| h.is_unpaid_of(Some(business)))
                {
                    any = true;
                    plan.price += price_of(catalog, &h.good, h.qty)?;
                    plan.deposit += catalog.unit_deposit(&h.good).times(h.qty);
                    plan.paid.push(h.clone());
                    if let Some(item) = h.item {
                        // Gleicher Platz und gleiche ID: Bindings zeigen
                        // weiter auf den Posten, und Ware in der Hand bleibt
                        // dort.
                        plan.changes.push(ItemChange::Move {
                            item,
                            qty: h.qty,
                            to: carried(h.slot.unwrap_or(CarrySlot::Bag)),
                            owner: Some(household.clone()),
                            status: ItemStatus::Owned,
                        });
                    }
                    h.owner = Some(household.clone());
                    h.status = ItemStatus::Owned;
                }
                if !any {
                    return Err(GoodsError::NothingToPay);
                }
                plan.payment = Some((household.clone(), business.clone()));
            }
            Effect::StoreGoods(tag) => {
                let mut any = false;
                let mut kept = Vec::with_capacity(plan.held_after.len());
                for h in std::mem::take(&mut plan.held_after) {
                    if !h.has_tag(tag, actor.household, object.business, catalog) {
                        kept.push(h);
                        continue;
                    }
                    any = true;
                    if let Some(item) = h.item {
                        plan.changes.push(ItemChange::Move {
                            item,
                            qty: h.qty,
                            to: ItemLocation::InObject {
                                object: object.object,
                            },
                            owner: h.owner.clone(),
                            status: ItemStatus::Owned,
                        });
                    }
                }
                plan.held_after = kept;
                if !any {
                    return Err(GoodsError::NothingOwned { tag: tag.clone() });
                }
            }
            Effect::ConsumeTag(tag) => {
                let fits =
                    |h: &HeldGoods| h.has_tag(tag, actor.household, object.business, catalog);
                // Reihenfolge: getragen aus dem laufenden Task, getragen
                // (kleinste ID), im Objekt mit eigenem Haushalt (kleinste
                // ID).
                let held = plan
                    .held_after
                    .iter()
                    .position(|h| h.from_task && fits(h))
                    .or_else(|| {
                        plan.held_after
                            .iter()
                            .enumerate()
                            .filter(|(_, h)| fits(h))
                            .min_by_key(|(_, h)| h.item)
                            .map(|(i, _)| i)
                    });
                let eaten = if let Some(i) = held {
                    let h = &mut plan.held_after[i];
                    h.qty -= 1;
                    let eaten = h.clone();
                    if h.qty == 0 {
                        plan.held_after.remove(i);
                    }
                    eaten
                } else {
                    let i = stock
                        .iter()
                        .position(|s| s.qty > 0 && fits(s))
                        .ok_or_else(|| GoodsError::NothingOwned { tag: tag.clone() })?;
                    let s = &mut stock[i];
                    s.qty -= 1;
                    let eaten = s.clone();
                    stock.retain(|s| s.qty > 0);
                    eaten
                };
                let def = catalog
                    .goods
                    .get(&eaten.good)
                    .ok_or_else(|| GoodsError::UnknownGood(eaten.good.clone()))?;
                for (need, gain) in &def.gains {
                    *plan.gains.entry(need.clone()).or_default() += gain;
                }
                plan.alcohol += u32::from(def.alcohol);
                // Rest (Issue #79) am Platz des verbrauchten Stücks. In der
                // Schätzung steht er nur in der Sicht.
                let at = match eaten.slot {
                    Some(slot) => carried(slot),
                    None => ItemLocation::InObject {
                        object: object.object,
                    },
                };
                let rest = carry::remains_change(&eaten.good, eaten.owner.as_ref(), at, catalog);
                if let Some(ItemChange::Create { good, .. }) = &rest {
                    let view = HeldGoods {
                        item: None,
                        good: good.clone(),
                        qty: 1,
                        // Kein Binding zeigt auf ihn.
                        from_task: false,
                        ..eaten.clone()
                    };
                    match eaten.slot {
                        Some(_) => plan.held_after.push(view),
                        None => stock.push(view),
                    }
                }
                if let Some(item) = eaten.item {
                    plan.changes.push(ItemChange::Consume { item, qty: 1 });
                    plan.changes.extend(rest);
                }
            }
            // Gegenstands-Interaktionen plant `item_actions::plan_item`.
            Effect::PickUpItem
            | Effect::PutDownItem { .. }
            | Effect::StowItem
            | Effect::PutItemInto
            | Effect::ConsumeItem
            | Effect::SetFlag(..)
            | Effect::SetCondition { .. }
            | Effect::ChangeNeed(..)
            | Effect::ChangeNeedOverTime(..)
            | Effect::TransferMoney { .. }
            | Effect::SetStatus { .. }
            | Effect::ApplyForJob
            | Effect::QuitJob
            // Die eingelagerten Sachen gibt `player::lodging` heraus.
            | Effect::Lodging(_)
            | Effect::Estate(_)
            | Effect::Gig(
                GigStep::TakeCrates
                | GigStep::TakeRepair
                | GigStep::TakeShift
                | GigStep::GiveBack
                | GigStep::Repair,
            ) => {}
            // Kistenjob (Issue #170): eine Kiste von der Palette in beide Hände. Sie bleibt
            // Ware des Ladens und ist nie unbezahlt, also schuldet er nichts.
            Effect::Gig(GigStep::PickUp) => {
                let s = stock
                    .iter_mut()
                    .find(|s| catalog.has_tag(&s.good, GIG_CRATE_TAG) && s.qty > 0)
                    .ok_or_else(no_crate)?;
                let slot = slot_for(&plan.held_after, &s.good)?;
                s.qty -= 1;
                let piece = HeldGoods {
                    item: None,
                    qty: 1,
                    slot: Some(slot),
                    from_task: true,
                    ..s.clone()
                };
                if let Some(item) = s.item {
                    plan.changes.push(ItemChange::Move {
                        item,
                        qty: 1,
                        to: carried(slot),
                        owner: s.owner.clone(),
                        status: s.status,
                    });
                }
                stock.retain(|s| s.qty > 0);
                plan.held_after.push(piece);
            }
            // Ins Regal des Ladens, dem sie gehört.
            Effect::Gig(GigStep::Drop) => {
                let i = (plan.held_after.iter())
                    .position(|h| {
                        catalog.has_tag(&h.good, GIG_CRATE_TAG)
                            && h.owner.is_some()
                            && h.owner.as_ref() == object.business
                    })
                    .ok_or_else(no_crate)?;
                let h = plan.held_after.remove(i);
                if let Some(item) = h.item {
                    plan.changes.push(ItemChange::Move {
                        item,
                        qty: h.qty,
                        to: ItemLocation::InObject {
                            object: object.object,
                        },
                        owner: h.owner,
                        status: h.status,
                    });
                }
            }
            // Haushalt (Issue #52, Entwurf 1.4): eine Portion eigener Ware
            // aus dem Objekt (Kühlschrank) in die Tasche. Kleinste ID zuerst.
            Effect::TakeOwnGoods(tag) => {
                let household = actor.household.ok_or(GoodsError::NoHousehold)?;
                let i = stock
                    .iter()
                    .position(|s| {
                        s.qty > 0
                            && s.status == ItemStatus::Owned
                            && s.owner.as_ref() == Some(household)
                            && s.has_tag(tag, Some(household), object.business, catalog)
                    })
                    .ok_or_else(|| GoodsError::NothingOwned { tag: tag.clone() })?;
                let s = &mut stock[i];
                let good = s.good.clone();
                let slot = slot_for(&plan.held_after, &good)?;
                s.qty -= 1;
                if let Some(item) = s.item {
                    plan.bind_change = Some(plan.changes.len());
                    plan.changes.push(ItemChange::Move {
                        item,
                        qty: 1,
                        to: carried(slot),
                        owner: Some(household.clone()),
                        status: ItemStatus::Owned,
                    });
                }
                stock.retain(|s| s.qty > 0);
                plan.held_after.push(HeldGoods {
                    item: None,
                    good,
                    qty: 1,
                    owner: Some(household.clone()),
                    status: ItemStatus::Owned,
                    slot: Some(slot),
                    from_task: true,
                });
            }
            // Einkauf auf Vorrat (Entwurf 1.4): unbezahlt aus der Auslage,
            // Menge nach Bedarf, Haushaltsgröße, Posten und Kasse. Ein Posten,
            // ein Move; den Rest fängt ein Folgekauf. Nur Portionsware
            // (Ladeprüfung), also immer in die Tasche.
            Effect::TakeGoodsForPantry {
                good,
                max_per_member,
            } => {
                let price = gross_price(catalog, good)?;
                let business = object.business.ok_or(GoodsError::NoBusiness)?;
                let need = actor
                    .pantry_need
                    .min(max_per_member.saturating_mul(actor.members));
                if need == 0 {
                    return Err(GoodsError::NothingNeeded);
                }
                let afford = affordable(actor.balance, price);
                if afford == 0 {
                    return Err(GoodsError::CannotAfford { good: good.clone() });
                }
                let unpaid = ItemStatus::Unpaid {
                    display: object.object,
                };
                let s = stock
                    .iter_mut()
                    .find(|s| {
                        s.good == *good
                            && s.owner.as_ref() == Some(business)
                            && s.status == ItemStatus::Owned
                            && s.qty > 0
                    })
                    .ok_or_else(|| GoodsError::OutOfStock { good: good.clone() })?;
                let qty = need.min(afford).min(s.qty);
                s.qty -= qty;
                if let Some(item) = s.item {
                    plan.bind_change = Some(plan.changes.len());
                    plan.changes.push(ItemChange::Move {
                        item,
                        qty,
                        to: carried(CarrySlot::Bag),
                        owner: Some(business.clone()),
                        status: unpaid,
                    });
                }
                stock.retain(|s| s.qty > 0);
                plan.held_after.push(HeldGoods {
                    item: None,
                    good: good.clone(),
                    qty,
                    owner: Some(business.clone()),
                    status: unpaid,
                    slot: Some(CarrySlot::Bag),
                    from_task: true,
                });
            }
            // Tafel (Entwurf 6.2): Die Portionen entstehen in der Tasche,
            // Eigentümer der Haushalt, ohne Geldfluss. Die ID vergibt
            // `Items::apply`.
            Effect::ReceiveGoods { good, per_member } => {
                net_price(catalog, good)?;
                let household = actor.household.ok_or(GoodsError::NoHousehold)?;
                let qty = actor
                    .food_bank_need
                    .min(per_member.saturating_mul(actor.members));
                if qty == 0 {
                    return Err(GoodsError::NothingNeeded);
                }
                plan.bind_change = Some(plan.changes.len());
                plan.changes.push(ItemChange::Create {
                    good: good.clone(),
                    qty,
                    owner: Some(household.clone()),
                    status: ItemStatus::Owned,
                    at: carried(CarrySlot::Bag),
                    reason: CreateReason::FoodBank,
                });
                plan.held_after.push(HeldGoods {
                    item: None,
                    good: good.clone(),
                    qty,
                    owner: Some(household.clone()),
                    status: ItemStatus::Owned,
                    slot: Some(CarrySlot::Bag),
                    from_task: true,
                });
            }
            // Leergut (Issue #79): eigenes, nach `ItemId`, Stück für Stück,
            // solange es hineinpasst. Was nicht passt, bleibt beim Akteur;
            // Kleineres dahinter geht noch. Erwartetes Leergut der Schätzung
            // hat die größte ID, also kommt es zuletzt.
            Effect::ReturnDeposit => {
                let household = actor.household.ok_or(GoodsError::NoHousehold)?;
                let business = object.business.ok_or(GoodsError::NoBusiness)?;
                let mut order: Vec<usize> = (0..plan.held_after.len())
                    .filter(|&i| {
                        plan.held_after[i].has_tag(
                            DEPOSIT_TAG,
                            actor.household,
                            object.business,
                            catalog,
                        )
                    })
                    .collect();
                if order.is_empty() {
                    let tag = DEPOSIT_TAG.to_owned();
                    return Err(GoodsError::NothingOwned { tag });
                }
                order.sort_by_key(|&i| {
                    let item = plan.held_after[i].item;
                    (item.is_none(), item)
                });
                let used = carry::container_load(stock.iter().map(|s| (&*s.good, s.qty)), catalog);
                let mut free = object
                    .container
                    .map_or(0, |c| c.volume.saturating_sub(used));
                let mut payout = Money::ZERO;
                for i in order {
                    let h = &mut plan.held_after[i];
                    // Ware mit Pfand hat eine Größe (Ladeprüfung).
                    let Some(volume) = catalog.size(&h.good).map(carry::container_volume) else {
                        continue;
                    };
                    let n = h.qty.min(free / volume);
                    if n == 0 {
                        continue;
                    }
                    free -= n * volume;
                    payout += catalog.unit_deposit(&h.good).times(n);
                    plan.returned.push(HeldGoods {
                        qty: n,
                        ..h.clone()
                    });
                    if let Some(item) = h.item {
                        plan.changes.push(ItemChange::Move {
                            item,
                            qty: n,
                            to: ItemLocation::InObject {
                                object: object.object,
                            },
                            owner: Some(business.clone()),
                            status: ItemStatus::Owned,
                        });
                    }
                    h.qty -= n;
                }
                if plan.returned.is_empty() {
                    return Err(GoodsError::MachineFull);
                }
                plan.held_after.retain(|h| h.qty > 0);
                plan.payout = Some((business.clone(), household.clone(), payout));
            }
            // Herrenloses Leergut (Issue #79), das kein anderer sperrt; mit
            // laufendem Anspruch genau dessen Posten. Nach `ItemId` und Stück für
            // Stück, solange es sich tragen lässt. Was keinen Platz findet
            // (Kasten bei belegter Hand), bleibt liegen; Kleineres dahinter
            // geht noch.
            Effect::CollectDeposit { from } => {
                let household = actor.household.ok_or(GoodsError::NoHousehold)?;
                let mut no_space = None;
                for s in &mut stock {
                    let free = s.owner.is_none()
                        && s.status == ItemStatus::Owned
                        && catalog.has_tag(&s.good, DEPOSIT_TAG)
                        && s.item
                            .zip(object.locks)
                            .is_none_or(|(item, locks)| locks.allows(actor.agent, item));
                    if !free {
                        continue;
                    }
                    let mut slots: Vec<(CarrySlot, u32)> = Vec::new();
                    for _ in 0..s.qty {
                        let Ok(slot) = slot_for(&plan.held_after, &s.good) else {
                            no_space.get_or_insert_with(|| s.good.clone());
                            break;
                        };
                        plan.held_after.push(HeldGoods {
                            item: None,
                            good: s.good.clone(),
                            qty: 1,
                            owner: Some(household.clone()),
                            status: ItemStatus::Owned,
                            slot: Some(slot),
                            from_task: false,
                        });
                        match slots.last_mut() {
                            Some((last, n)) if *last == slot => *n += 1,
                            _ => slots.push((slot, 1)),
                        }
                    }
                    let taken: u32 = slots.iter().map(|(_, n)| n).sum();
                    if taken == 0 {
                        continue;
                    }
                    plan.collected.push(HeldGoods {
                        qty: taken,
                        ..s.clone()
                    });
                    if let Some(item) = s.item {
                        plan.changes.extend(slots.into_iter().map(|(slot, qty)| {
                            ItemChange::Move {
                                item,
                                qty,
                                to: carried(slot),
                                owner: Some(household.clone()),
                                status: ItemStatus::Owned,
                            }
                        }));
                    }
                    s.qty -= taken;
                }
                // Ein Raum lässt sich auch vergeblich absuchen.
                if plan.collected.is_empty() && *from == CollectScope::Container {
                    return Err(no_space.map_or(GoodsError::NothingToCollect, |good| {
                        GoodsError::NoCarrySpace { good }
                    }));
                }
                stock.retain(|s| s.qty > 0);
            }
            // Herstellung (Issue #51, Entwurf 3.1): höchstens bis zum
            // Fehlbestand (nach früheren Effekten derselben Interaktion),
            // verteilt auf die Auslagen; Zutaten zum Einkaufspreis. Ohne
            // Produktionssicht (Einheit ohne Betriebsverweis, etwa das
            // Testviertel) ohne Wirkung. Liefert nie `StockFull`; das prüft
            // `production_blocked` an den Startstellen.
            Effect::ProduceGoods { good, qty } => {
                plan.produce_requested = true;
                let Some(p) = object.production else {
                    continue;
                };
                let done = plan.produced.get(good).copied().unwrap_or(0);
                let open = p
                    .shortfall
                    .get(good)
                    .copied()
                    .unwrap_or(0)
                    .saturating_sub(done);
                let n = (*qty).min(open);
                if n == 0 {
                    continue;
                }
                let unit = catalog
                    .goods
                    .get(good)
                    .ok_or_else(|| GoodsError::UnknownGood(good.clone()))?
                    .purchase_price;
                // Bestand je Auslage nach früheren Effekten dieser Interaktion.
                let stocks: Vec<(ObjectId, u32)> = p
                    .displays
                    .get(good)
                    .map(Vec::as_slice)
                    .unwrap_or_default()
                    .iter()
                    .map(|&(object, stock)| {
                        let earlier: u32 = plan
                            .changes
                            .iter()
                            .filter_map(|c| match c {
                                ItemChange::Create {
                                    good: g,
                                    qty,
                                    at: ItemLocation::InObject { object: o },
                                    reason: CreateReason::Produced,
                                    ..
                                } if g == good && *o == object => Some(*qty),
                                _ => None,
                            })
                            .sum();
                        (object, stock + earlier)
                    })
                    .collect();
                let mut made = 0;
                for (display, add) in crate::business::distribute(&stocks, n) {
                    made += add;
                    plan.changes.push(ItemChange::Create {
                        good: good.clone(),
                        qty: add,
                        owner: Some(p.business.clone()),
                        status: ItemStatus::Owned,
                        at: ItemLocation::InObject { object: display },
                        reason: CreateReason::Produced,
                    });
                }
                if made > 0 {
                    plan.production_cost += Money::from_cents(unit.cents() * i64::from(made));
                    *plan.produced.entry(good.clone()).or_default() += made;
                    plan.producer = Some(p.business.clone());
                }
            }
        }
    }
    Ok(plan)
}

/// [`plan_effects`] mit den Sichten aus der Welt (Abschluss, Entwurf 3.3).
/// Waren-Bindings des Tasks (`from_task`) kommen aus den `Binding::Item`
/// aller Rahmen des `CurrentTask` in der Welt; beim Abschluss ist er
/// aktuell (eingefügt beim Start der Interaktion).
pub(crate) fn plan_in_world(
    world: &World,
    agent: Entity,
    object: Entity,
    interaction: &Interaction,
) -> Result<GoodsPlan, GoodsError> {
    let task_items = task_items_in_world(world, agent);
    let actor = ActorInWorld::of(world, agent, &task_items).ok_or(GoodsError::NoHousehold)?;
    let object = ObjectInWorld::of(world, object, interaction).ok_or(GoodsError::NoBusiness)?;
    plan_effects(
        interaction,
        &actor.view(),
        &object.view(),
        world.resource::<GoodsCatalog>(),
    )
}

/// Posten, auf die ein Waren-Binding des laufenden Tasks in der Welt zeigt
/// (alle Rahmen). Leer ohne Task.
pub(crate) fn task_items_in_world(world: &World, agent: Entity) -> Vec<ItemId> {
    world
        .get::<crate::execution::CurrentTask>(agent)
        .map(|task| task.frames.iter().flat_map(|f| f.items()).collect())
        .unwrap_or_default()
}

/// Bezahlte Ware je Warentyp (Stück), nach Warentyp.
pub(crate) fn paid_by_good(paid: &[HeldGoods]) -> Vec<(String, u32)> {
    let mut by_good: BTreeMap<&str, u32> = BTreeMap::new();
    for h in paid {
        *by_good.entry(h.good.as_str()).or_default() += h.qty;
    }
    by_good
        .into_iter()
        .map(|(good, qty)| (good.to_owned(), qty))
        .collect()
}

/// Getragene Ware eines Agenten als Sicht, nach `ItemId`. `task_items` sind
/// die Posten, auf die ein Waren-Binding des laufenden Tasks zeigt (aus dem
/// Rahmen des Aufrufers). Ohne getragene Ware entsteht keine Allokation.
pub(crate) fn held_in_world(
    world: &World,
    agent: AgentId,
    task_items: &[ItemId],
) -> Vec<HeldGoods> {
    world
        .resource::<Items>()
        .carried_by(agent)
        .map(|(id, item)| HeldGoods::of(id, item, task_items.contains(&id)))
        .collect()
}

/// Ware im Objekt als Sicht, nach `ItemId`.
fn stock_in_world(world: &World, object: ObjectId) -> Vec<HeldGoods> {
    world
        .resource::<Items>()
        .in_object(object)
        .map(|(id, item)| HeldGoods::of(id, item, false))
        .collect()
}

/// Was im Raum lose liegt und in öffentlichen Behältern steckt, nach `ItemId`
/// (`CollectScope::Place`).
fn stock_in_room(world: &World, room: PlaceId) -> Vec<HeldGoods> {
    let types = &world.resource::<crate::objects::ObjectCatalog>().objects;
    let public = |&&(_, entity): &&(ObjectId, Entity)| {
        let smart = world.get::<crate::objects::SmartObject>(entity);
        smart
            .and_then(|o| types.get(&o.type_id)?.container.as_ref())
            .is_some_and(|c| c.public)
    };
    let items = world.resource::<Items>();
    let objects = &world.resource::<crate::objects::ObjectsByPlace>().0;
    let bins = objects.get(&room).into_iter().flatten().filter(public);
    let mut stock: Vec<HeldGoods> = bins
        .flat_map(|&(bin, _)| items.in_object(bin))
        .chain(items.loose_in(room))
        .map(|(id, item)| HeldGoods::of(id, item, false))
        .collect();
    stock.sort_unstable_by_key(|h| h.item);
    stock
}

/// Warensicht des Akteurs aus der Welt (Kasse, Haushalt, Tasche). Die Sicht
/// [`ActorGoods`] leiht sich daraus.
#[derive(Clone, Debug)]
pub(crate) struct ActorInWorld {
    pub agent: AgentId,
    pub household: Option<AccountId>,
    pub balance: Option<Money>,
    pub held: Vec<HeldGoods>,
    /// Tragkapazität (Issue #79).
    pub capacity: CarryCapacity,
    /// Mitglieder des Haushalts (Issue #52), 0 ohne Haushalt.
    pub members: u32,
    /// Fehlmenge bis zum Ziel der aktiven Haushaltsaufgabe (Issue #52).
    pub pantry_need: u32,
    /// Portionen, die ihm die Tafel höchstens gibt.
    pub food_bank_need: u32,
    /// Hat der Haushalt eine Wohnung?
    pub housed: Option<bool>,
    /// Rechte am Objekt (Issue #54).
    pub rights: ActorRights,
    /// Laufende Status-Effekte (Issue #57).
    pub statuses: Vec<String>,
}

impl ActorInWorld {
    /// Der Agent hinter `entity`; `task_items` wie bei [`held_in_world`].
    /// `None` ohne Agent-Komponente.
    pub(crate) fn of(world: &World, entity: Entity, task_items: &[ItemId]) -> Option<Self> {
        let agent = world.get::<crate::components::Agent>(entity)?.id;
        let household = crate::economy::household_account(world, entity);
        let balance = household
            .as_ref()
            .and_then(|id| world.resource::<crate::economy::Ledger>().balance(id));
        Some(Self {
            agent,
            household,
            balance,
            held: held_in_world(world, agent, task_items),
            capacity: CarryCapacity::of(world, entity),
            members: crate::economy::household_members(world, entity),
            pantry_need: crate::household::pantry_need_of(world, entity),
            food_bank_need: crate::household::food_bank_need_of(world, entity),
            housed: crate::household::housed(world, entity),
            rights: ActorRights::of(world, agent),
            statuses: crate::status::active_ids(world, entity),
        })
    }

    pub(crate) fn view(&self) -> ActorGoods<'_> {
        ActorGoods {
            agent: self.agent,
            household: self.household.as_ref(),
            balance: self.balance,
            held: &self.held,
            capacity: self.capacity,
            members: self.members,
            pantry_need: self.pantry_need,
            food_bank_need: self.food_bank_need,
            housed: self.housed,
            rights: self.rights,
            statuses: &self.statuses,
        }
    }
}

/// Warensicht eines Objekts aus der Welt. Den Bestand liest sie nur, wenn
/// der Vertrag der Interaktion ihn braucht ([`needs_goods_view`]); sonst
/// bleibt er leer und ohne Allokation (Entwurf 6.5).
pub(crate) struct ObjectInWorld<'w> {
    pub object: ObjectId,
    pub business: Option<&'w AccountId>,
    pub stock: Vec<HeldGoods>,
    pub production: Option<ProductionView>,
    pub container: Option<&'w ContainerDef>,
    pub locks: Option<Locks<'w>>,
}

impl<'w> ObjectInWorld<'w> {
    pub(crate) fn of(
        world: &'w World,
        object_entity: Entity,
        interaction: &Interaction,
    ) -> Option<Self> {
        let smart = world.get::<crate::objects::SmartObject>(object_entity)?;
        let needed = needs_goods_view(interaction);
        let business = needed
            .then(|| {
                world
                    .resource::<crate::economy::AccountDirectory>()
                    .business_by_place
                    .get(&smart.place)
            })
            .flatten();
        let stock = match city_content::collect_scope(interaction) {
            Some(CollectScope::Place) => stock_in_room(world, smart.place),
            _ if needed => stock_in_world(world, smart.id),
            _ => Vec::new(),
        };
        // Produktionssicht nur für `ProduceGoods` an einem Betrieb mit
        // Betriebsdefinition (Issue #51).
        let production = business
            .filter(|_| {
                interaction
                    .effects
                    .iter()
                    .any(|e| matches!(e, Effect::ProduceGoods { .. }))
            })
            .and_then(|b| crate::business::production_view(world, b, interaction));
        // Behälter nur für die Leergutrückgabe (Issue #79).
        let container = city_content::returns_deposit(interaction)
            .then(|| {
                let types = &world.resource::<crate::objects::ObjectCatalog>().objects;
                types.get(&smart.type_id)?.container.as_ref()
            })
            .flatten();
        Some(Self {
            object: smart.id,
            business,
            stock,
            production,
            container,
            locks: city_content::collects_deposit(interaction).then(|| Locks::of(world)),
        })
    }

    pub(crate) fn view(&self) -> ObjectGoods<'_> {
        ObjectGoods {
            object: self.object,
            business: self.business,
            stock: &self.stock,
            production: self.production.as_ref(),
            container: self.container,
            locks: self.locks,
        }
    }
}

// ---------------------------------------------------------------------------
// Welt-Invarianten (Entwurf 1.2)
// ---------------------------------------------------------------------------

/// Unbezahlte Posten bei Agenten ohne laufenden Task (Abnahme: immer 0).
/// Ohne Task gäbe es kein `ReturnGoods`, die Ware bliebe liegen. Der Spieler darf
/// sie tragen, solange er in der Einheit des Betriebs ist (Notiz 0050).
pub fn unpaid_without_task(world: &World) -> usize {
    let agents = world.resource::<crate::scheduler::AgentIndex>();
    world
        .resource::<Items>()
        .iter()
        .filter(|(_, item)| matches!(item.status, ItemStatus::Unpaid { .. }))
        .filter(|(_, item)| match item.location {
            ItemLocation::Carried { agent, .. } => agents.0.get(&agent).is_none_or(|&entity| {
                if crate::player::by_hand(world, entity) {
                    return !crate::player::may_carry(world, entity, item);
                }
                world.get::<crate::execution::CurrentTask>(entity).is_none()
            }),
            ItemLocation::InObject { .. } | ItemLocation::Loose { .. } => false,
        })
        .count()
}

/// Testmarke: Ein Test legt bewusst einen Zustand an, den es im Spiel nicht
/// gibt (unbezahlte Ware ohne Task), und prüft, wie die Sim damit umgeht.
/// Solange die Ressource steht, entfällt die Prüfung am Tickende.
#[cfg(test)]
#[derive(Resource, Default)]
pub(crate) struct CraftedGoodsForTest;

/// Welt-Invarianten der Waren, die [`Items`] allein nicht kennt:
/// [`dangling_items`], [`claims::mismatched_claims`] und [`misfitting_items`].
/// Die Verstöße als Text, leer, wenn alles stimmt. `despawn_agent` verletzt sie kurz; geprüft wird deshalb
/// nicht in [`Items::apply`], sondern am Tickende (Debug-Builds), in Tests und
/// am Tagesende.
pub fn world_invariant_violations(world: &World) -> Vec<String> {
    let mut found = dangling_items(world);
    found.extend(claims::mismatched_claims(world));
    found.extend(misfitting_items(world));
    found
}

/// Verstöße, die allein im Zustand liegen (Entwurf 1.2): Jeder Träger lebt
/// (`AgentIndex`), jedes Objekt steht (`ObjectIndex`), niemand ohne Task trägt
/// unbezahlte Ware, und jeder Anspruch gilt (`claims`).
pub(crate) fn dangling_items(world: &World) -> Vec<String> {
    let agents = world.resource::<crate::scheduler::AgentIndex>();
    let objects = world.resource::<crate::objects::ObjectIndex>();
    let mut found = Vec::new();
    for (id, item) in world.resource::<Items>().iter() {
        match item.location {
            ItemLocation::Carried { agent, .. } if !agents.0.contains_key(&agent) => {
                found.push(format!(
                    "{id} ({}) bei {agent}, den es nicht gibt",
                    item.good
                ));
            }
            ItemLocation::InObject { object } if !objects.0.contains_key(&object) => {
                found.push(format!(
                    "{id} ({}) in {object}, das es nicht gibt",
                    item.good
                ));
            }
            _ => {}
        }
    }
    let unpaid = unpaid_without_task(world);
    if unpaid > 0 {
        found.push(format!("{unpaid} unbezahlte Posten bei Agenten ohne Task"));
    }
    found.extend(claims::broken_claims(world));
    found
}

/// Verstöße gegen Größen und Lagen aus dem Content (Issue #79): Jedes Stück
/// passt auf seinen Tragplatz, Taschen und Behälter sind nicht überfüllt, lose
/// Gegenstände liegen in einem Raum mit Grundriss und innerhalb davon. Beim
/// Laden eines Speicherstands heißt das: Der Content hat sich geändert.
pub(crate) fn misfitting_items(world: &World) -> Vec<String> {
    let agents = &world.resource::<crate::scheduler::AgentIndex>().0;
    let places = world.resource::<crate::ai::PlaceIndex>();
    let catalog = world.resource::<GoodsCatalog>();
    let mut found = Vec::new();
    let mut bags: BTreeMap<AgentId, u32> = BTreeMap::new();
    let mut contents: BTreeMap<ObjectId, u32> = BTreeMap::new();
    for (id, item) in world.resource::<Items>().iter() {
        let size = catalog.size(&item.good);
        match item.location {
            ItemLocation::Carried { agent, slot } => {
                if !carry::size_fits(slot, size) {
                    found.push(format!(
                        "{id} ({}, Größe {size:?}) bei {agent} auf {slot:?}",
                        item.good
                    ));
                }
                if slot == CarrySlot::Bag {
                    *bags.entry(agent).or_default() += carry::volume_in_bag(size, item.qty);
                }
            }
            ItemLocation::InObject { object } => {
                let volume = size.map_or(0, carry::container_volume);
                *contents.entry(object).or_default() += volume.saturating_mul(item.qty);
            }
            ItemLocation::Loose { room, pose, .. } => {
                match places.meta(room).and_then(|m| m.rect) {
                    None => found.push(format!(
                        "{id} ({}) lose in {room}, einem Ort ohne Grundriss",
                        item.good
                    )),
                    Some(rect) if !pose.is_inside(&rect) => found.push(format!(
                        "{id} ({}) liegt mit {pose:?} außerhalb von {room}",
                        item.good
                    )),
                    Some(_) => {}
                }
            }
        }
    }
    for (agent, used) in bags {
        let Some(&entity) = agents.get(&agent) else {
            continue;
        };
        let capacity = CarryCapacity::of(world, entity).bag_volume;
        if used > capacity {
            found.push(format!(
                "Tasche von {agent} überfüllt: Volumen {used} von {capacity}"
            ));
        }
    }
    for (object, used) in contents {
        let container = loose::container_of(world, object);
        if let Some((_, def)) = container.filter(|(_, def)| used > def.volume) {
            found.push(format!(
                "Behälter {object} überfüllt: Volumen {used} von {}",
                def.volume
            ));
        }
    }
    found
}

// ---------------------------------------------------------------------------
// Rückgabe, Wegzug, Kasse (Entwurf 1.4, 4.2, 4.3, 4.5, 6.3)
// ---------------------------------------------------------------------------

/// Ergebnis einer Rückgabe (für `GoodsReturned`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Returned {
    pub item: ItemId,
    pub good: String,
    pub qty: u32,
    pub display: ObjectId,
    pub cause: ReturnCause,
}

/// Kompensation `ReturnGoods` (Entwurf 4.2): Der unbezahlte Posten `item`
/// geht ganz zurück in seine Auslage, Status `Owned`, Eigentümer bleibt der
/// Betrieb; dort wird zusammengefasst (die kleinere ID bleibt). Zählt
/// `returned[(good, cause)]`.
///
/// **Die Selbstprüfung ist tragend:** Nur ein Posten, der existiert, als
/// `Carried` bei `agent` liegt und `Unpaid` ist, geht zurück; sonst `None`
/// ohne Änderung. Abbrüche über fremde Agenten (Partnerabbruch, Zustellung
/// eines Rufs) lesen den `CurrentTask` frisch aus der Welt, während der
/// Abschluss eines Schritts bis zum Einfügen auf einer lokalen Kopie
/// arbeitet; einen doppelten oder veralteten Aufruf (auch `despawn_agent`
/// nach einem Abbruch oder das Netz in `drop_task`) fängt nur diese Prüfung.
pub(crate) fn return_goods(
    world: &mut World,
    agent: AgentId,
    item: ItemId,
    cause: ReturnCause,
) -> Option<Returned> {
    let (good, qty, owner, display) = {
        let post = world.resource::<Items>().get(item)?;
        let ItemStatus::Unpaid { display } = post.status else {
            return None;
        };
        if !matches!(post.location, ItemLocation::Carried { agent: a, .. } if a == agent) {
            return None;
        }
        (post.good.clone(), post.qty, post.owner.clone(), display)
    };
    let display = if world
        .resource::<crate::objects::ObjectIndex>()
        .0
        .contains_key(&display)
    {
        display
    } else {
        // Im MVP nie (Objekte werden nicht entfernt): die Auslage des
        // Betriebs mit der kleinsten `ObjectId`, die den Warentyp anbietet.
        let fallback = fallback_display(world, owner.as_ref(), &good);
        debug_assert!(fallback.is_some(), "keine Auslage für `{good}`");
        fallback?
    };
    let change = ItemChange::Move {
        item,
        qty,
        to: ItemLocation::InObject { object: display },
        owner,
        status: ItemStatus::Owned,
    };
    let mut items = world.resource_mut::<Items>();
    if let Err(err) = items.apply(&[change]) {
        debug_assert!(false, "Rückgabe von {item} abgelehnt: {err}");
        return None;
    }
    items.record_return(&good, cause, qty);
    Some(Returned {
        item,
        good,
        qty,
        display,
        cause,
    })
}

/// Auslage des Betriebs `owner` mit der kleinsten `ObjectId`, deren Typ eine
/// Interaktion mit `TakeGoods(good)` oder `TakeGoodsForPantry` für `good`
/// anbietet ([`taken_good`]).
fn fallback_display(world: &World, owner: Option<&AccountId>, good: &str) -> Option<ObjectId> {
    let owner = owner?;
    let catalog = world.resource::<crate::objects::ObjectCatalog>();
    let directory = world.resource::<crate::economy::AccountDirectory>();
    world
        .resource::<crate::objects::ObjectIndex>()
        .0
        .iter()
        .find(|&(_, &entity)| {
            let Some(smart) = world.get::<crate::objects::SmartObject>(entity) else {
                return false;
            };
            directory.business_by_place.get(&smart.place) == Some(owner)
                && catalog.objects.get(&smart.type_id).is_some_and(|def| {
                    def.interactions
                        .iter()
                        .filter_map(|id| catalog.interactions.get(id))
                        .any(|i| i.effects.iter().any(|e| taken_good(e) == Some(good)))
                })
        })
        .map(|(&id, _)| id)
}

/// Alle unbezahlten Posten, die `agent` trägt, zurück in ihre Auslagen (nach
/// `ItemId`; je Posten [`return_goods`] mit derselben Selbstprüfung).
/// Wegzug (`AgentRemoved`) und Sicherheitsnetz in `drop_task` (`TaskEnded`).
pub(crate) fn return_all_unpaid(
    world: &mut World,
    agent: AgentId,
    cause: ReturnCause,
) -> Vec<Returned> {
    let unpaid: Vec<ItemId> = world
        .resource::<Items>()
        .carried_by(agent)
        .filter(|(_, item)| matches!(item.status, ItemStatus::Unpaid { .. }))
        .map(|(id, _)| id)
        .collect();
    unpaid
        .into_iter()
        .filter_map(|item| return_goods(world, agent, item, cause))
        .collect()
}

/// Wegzug (Entwurf 4.5): Alles, was `agent` noch trägt, verlässt das
/// Viertel (`Depart(MovingAway)`); hat sein Haushalt das Viertel verlassen
/// (`household_left`), auch dessen Ware in Objekten, und seine losen
/// Gegenstände werden herrenlos ([`loose::release_household`]). Ein
/// Nachmieter erbt nichts. Unbezahlte Ware ist vorher zurückgegeben
/// ([`return_all_unpaid`]). Die Erhaltung bleibt exakt.
pub(crate) fn depart_with(world: &mut World, agent: AgentId, household_left: Option<&AccountId>) {
    let carried: Vec<ItemChange> = world
        .resource::<Items>()
        .carried_by(agent)
        .map(|(item, _)| ItemChange::Depart {
            item,
            reason: DepartReason::MovingAway,
        })
        .collect();
    let applied = world.resource_mut::<Items>().apply(&carried);
    debug_assert!(applied.is_ok(), "Abgang beim Wegzug abgelehnt: {applied:?}");
    if let Some(household) = household_left {
        loose::release_household(world, household);
    }
}

/// Nach einer erfolgreichen Belastung der Haushaltskasse `household`
/// (Entwurf 6.3): die Orte der Schlangen markieren, in denen Mitglieder des
/// Haushalts stehen, damit `settle_queues` die Vorderste ohne Deckung im
/// Folgetick weckt (Abbruch „Geld reicht nicht“) und kein Personal mehr
/// vergeblich ruft. Ohne Wartende passiert nichts. Wer außerhalb der Kette
/// `SimSet::Execute` bucht (Wochentakt), ruft danach selbst
/// `settle_queues`.
pub(crate) fn funds_changed(world: &mut World, household: &AccountId) {
    let AccountId::Household(hh) = household else {
        return;
    };
    let places: Vec<PlaceId> = {
        let Some(members) = world
            .resource::<crate::population::Households>()
            .0
            .get(hh)
            .map(|h| &h.members)
        else {
            return;
        };
        let queues = world.resource::<crate::queues::Queues>();
        members.iter().filter_map(|&m| queues.place_of(m)).collect()
    };
    let mut queues = world.resource_mut::<crate::queues::Queues>();
    for place in places {
        queues.mark(place);
    }
}

// ---------------------------------------------------------------------------
// Personal je Laden (Entwurf 6.4)
// ---------------------------------------------------------------------------

/// Wer an einem Ort Personal ist (`ai::is_staff_at`: Arbeitsplatz, dieselbe
/// Einheit oder Personalrechte der Rolle), je Ort nach `AgentId`. Abgeleitet
/// aus Rollen und Arbeitsorten, gepflegt beim Spawn mit Rolle und in
/// `despawn_agent`, dazu Vertretungen für ihre Schicht (Notiz 0094); nicht im Hash (wie `ObjectsByPlace`). `BTreeSet`, damit
/// Pflege und Neuaufbau gleich sind. Der Spieler steht auch mit einer Stelle nicht darin:
/// Der Betrieb verlässt sich nicht auf ihn (Notiz 0063). Grundlage von `StaffOnDuty` und #51.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct BusinessStaff(BTreeMap<PlaceId, BTreeSet<AgentId>>);

impl BusinessStaff {
    /// Personal an `place`, aufsteigend nach `AgentId`.
    pub fn at(&self, place: PlaceId) -> impl Iterator<Item = AgentId> + '_ {
        self.0.get(&place).into_iter().flatten().copied()
    }

    /// Trägt `agent` an allen Orten ein, an denen er mit seiner Rolle
    /// Personal ist.
    pub(crate) fn insert(
        &mut self,
        places: &crate::ai::PlaceIndex,
        agent: AgentId,
        role: (&crate::day_plan::Role, &city_content::RoleDef),
    ) {
        for place in places.places() {
            if crate::ai::is_staff_at(places, Some(role), place) {
                self.0.entry(place).or_default().insert(agent);
            }
        }
    }

    /// Trägt `agent` überall aus.
    pub(crate) fn remove(&mut self, agent: AgentId) {
        self.0.retain(|_, staff| {
            staff.remove(&agent);
            !staff.is_empty()
        });
    }

    /// Neuaufbau aus allen Agenten mit Rolle (Vergleich im Test).
    #[cfg(test)]
    pub(crate) fn rebuild(world: &World) -> Self {
        let places = world.resource::<crate::ai::PlaceIndex>();
        let catalog = world.resource::<crate::day_plan::RoleCatalog>();
        let mut out = Self::default();
        for (&id, &entity) in &world.resource::<crate::scheduler::AgentIndex>().0 {
            let Some(role) = crate::business::substitute::current_role(world, entity) else {
                continue;
            };
            let stint = crate::business::substitute::stint_of(world, entity);
            if crate::player::job::has_post(world, entity) || stint.is_some_and(|s| !s.covers) {
                continue;
            }
            if let Some(def) = catalog.roles.get(&role.role_id) {
                out.insert(places, id, (role, def));
            }
        }
        out
    }
}

#[cfg(test)]
mod carry_tests;
#[cfg(test)]
mod contract_tests;
#[cfg(test)]
mod gate_tests;
#[cfg(test)]
mod tests;
