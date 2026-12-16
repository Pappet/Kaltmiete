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
//! Teil bekommt eine neue ID, der Rest behält die alte. Getragene Posten
//! werden nie zusammengefasst. Alles läuft in sequentiellen Systemen; die
//! Reihenfolge von Rückgaben (Bewegungen ganzer Posten in eine Auslage)
//! ändert das Ergebnis nicht.
//!
//! Enum-Varianten hier nur anhängen; jede hat eine feste Hash-Kennung
//! (`hash_tag`).

use crate::determinism::StateHasher;
use crate::economy::AccountId;
use crate::execution::AbortReason;
use bevy_ecs::prelude::*;
use city_content::{GoodsBalance, GoodsDef, Registry};
use city_core::{AgentId, ItemId, Money, ObjectId};
use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------------------
// Ort, Status, Posten
// ---------------------------------------------------------------------------

/// Tragplatz. Varianten nur anhängen (2.15: Hände).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CarrySlot {
    /// Tasche (unbegrenzt bis 2.15).
    Bag,
}

impl CarrySlot {
    pub const fn hash_tag(self) -> u64 {
        match self {
            CarrySlot::Bag => 0,
        }
    }
}

/// Wo ein Posten liegt. Varianten nur anhängen (2.15: lose im Raum).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemLocation {
    /// Bei einer Person, auf einem Tragplatz.
    Carried { agent: AgentId, slot: CarrySlot },
    /// In einem Smart Object (Auslage, Kühlschrank).
    InObject { object: ObjectId },
}

impl ItemLocation {
    pub const fn hash_tag(self) -> u64 {
        match self {
            ItemLocation::Carried { .. } => 0,
            ItemLocation::InObject { .. } => 1,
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
        }
    }
}

/// Status eines Postens. Varianten nur anhängen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Warentyp-ID aus `goods.ron`.
    pub good: String,
    /// Menge, immer mindestens 1 (ein Posten mit 0 wird entfernt).
    pub qty: u32,
    /// Haushalt oder Betrieb (Notiz 0019); `None` heißt herrenlos (erst 2.15,
    /// in #49 entsteht kein solcher Posten).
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CreateReason {
    /// Eine leere Auslage füllt sich beim Nehmen selbst (Platzhalter bis 2.5).
    Restock,
}

impl CreateReason {
    pub const fn hash_tag(self) -> u64 {
        match self {
            CreateReason::Restock => 0,
        }
    }
}

/// Warum Ware das Viertel verlässt. Nur anhängen (2.15: Entsorgung u. a.).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DepartReason {
    /// Mit dem Haushalt weggezogen.
    MovingAway,
}

impl DepartReason {
    pub const fn hash_tag(self) -> u64 {
        match self {
            DepartReason::MovingAway => 0,
        }
    }
}

/// Warum unbezahlte Ware zurück in die Auslage ging. Nur anhängen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
}

/// Ergebnis einer übernommenen Folge von Änderungen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    /// Je Änderung die ID des Postens, an dem sie endet (neu erzeugt,
    /// abgeteilt, bewegt oder zusammengefasst); bei `Consume` und `Depart` die
    /// ID des betroffenen Postens.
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
    /// Abgeleitet: Posten je Träger bzw. je Objekt.
    by_agent: BTreeMap<AgentId, BTreeSet<ItemId>>,
    by_object: BTreeMap<ObjectId, BTreeSet<ItemId>>,
    counters: GoodsCounters,
}

impl Items {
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

    /// Posten ohne Eigentümer (in #49 immer 0).
    pub fn ownerless_count(&self) -> usize {
        self.posts.values().filter(|i| i.owner.is_none()).count()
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
    /// aus den Posten, gleiche Posten in einem Objekt zusammengefasst.
    pub fn check_invariants(&self) -> bool {
        let mut by_agent: BTreeMap<AgentId, BTreeSet<ItemId>> = BTreeMap::new();
        let mut by_object: BTreeMap<ObjectId, BTreeSet<ItemId>> = BTreeMap::new();
        for (&id, item) in &self.posts {
            if item.qty == 0 || id.raw() == 0 || id.raw() > self.last_id {
                return false;
            }
            if let ItemStatus::Unpaid { .. } = item.status
                && (!matches!(item.location, ItemLocation::Carried { .. })
                    || !matches!(item.owner, Some(AccountId::Business(_))))
            {
                return false;
            }
            match item.location {
                ItemLocation::Carried { agent, .. } => {
                    by_agent.entry(agent).or_default().insert(id);
                }
                ItemLocation::InObject { object } => {
                    let same = by_object.entry(object).or_default();
                    let merged = same.iter().all(|other| {
                        !self.posts[other].same_kind(&item.good, item.owner.as_ref(), item.status)
                    });
                    if !merged {
                        return false;
                    }
                    same.insert(id);
                }
            }
        }
        by_agent == self.by_agent && by_object == self.by_object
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
        }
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

    /// Gleicher Posten (Warentyp, Eigentümer, Status) im Objekt, ohne
    /// `exclude`; bei mehreren der mit der kleinsten ID.
    fn partner(
        &self,
        object: ObjectId,
        good: &str,
        owner: Option<&AccountId>,
        status: ItemStatus,
        exclude: Option<ItemId>,
    ) -> Option<ItemId> {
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
                    // Binding auf die ID bleibt gültig.
                    ItemLocation::Carried { .. } => None,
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

/// Menge > 0; unbezahlte Ware nur getragen und im Besitz eines Betriebs.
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
}

/// Abschnitt `goods` aus `balance.ron` (wie `QueueRules`).
#[derive(Resource, Clone, Copy, Debug)]
pub struct GoodsRules(pub GoodsBalance);

impl GoodsRules {
    pub fn from_registry(registry: &Registry) -> Self {
        Self(registry.balance.goods)
    }

    /// Eine leere Auslage füllt sich beim Nehmen selbst (Platzhalter bis 2.5).
    pub fn restock_on_demand(&self) -> bool {
        self.0.restock_on_demand
    }
}

#[cfg(test)]
mod tests;
