//! Gelegenheitsjobs am Schwarzen Brett (Issue #170, Notiz 0064): Kisten schleppen und kleine
//! Reparatur, nur für den Spieler.
//!
//! Morgens um 04:00 hängt [`GigBoard`] höchstens einen Job jeder Art aus, abends zur Frist
//! nimmt es sie ab. Alles Weitere folgt daraus: Was der Spieler gerade darf, steht in
//! [`GigRights`], und Vertrag, Schätzung und Aktionswahl fragen nur dort. Bewohner haben
//! diese Rechte nie.
//!
//! - **Kisten** sind echte Posten des Ladens, aber nur Verpackung ohne Preis. Was der Laden
//!   bestellt und bezahlt, bleibt Sache seiner Lieferung, mit und ohne Job. Wie weit er ist,
//!   steht nirgends extra: Offen ist, was auf der Palette steht oder er in der Hand hat.
//! - **Reparatur** ist ein offener, gemeldeter Mangel. Erst wenn der Spieler annimmt, beauftragt
//!   der Eigentümer dafür keinen Handwerker, längstens bis zur Frist. Gibt der Spieler ihn
//!   zurück oder kommt er nicht, hängt derselbe Mangel nie wieder aus.
//!
//! Ohne Spieler bleibt das Brett leer, und kein Hash ändert sich. Aushängen und Abhängen liegen
//! auf vollen Stunden, also im Takt, den auch der Ereignissprung rechnet.

use super::interact::{self, PlayerEventKind};
use super::job::{self, answer};
use super::mailbox::{self, Mailbox, MessageKind};
use super::{Player, by_hand, lives_at};
use crate::ai::PlaceIndex;
use crate::business::CustomerHoursView;
use crate::business::substitute::{self, Offer, ShiftView};
use crate::craft::{CraftJobs, JobOrigin, JobStatus};
use crate::determinism::StateHasher;
use crate::economy::{
    AccountDirectory, AccountId, BookingError, BookingPurpose, Bookings, Ledger, Party,
    household_account, post,
};
use crate::execution::{AbortReason, CurrentTask};
use crate::goods::{
    CreateReason, DepartReason, GoodsCatalog, ItemChange, ItemLocation, ItemStatus, Items,
};
use crate::maintenance::{Defect, DefectId, Defects};
use crate::objects::{ActiveInteraction, ObjectCatalog, ObjectIndex, SmartObject};
use crate::scheduler::AgentIndex;
use crate::world::{Clock, SimWorld};
use bevy_ecs::prelude::*;
use city_content::{
    AccessPurpose, GIG_CRATE_TAG, GIG_PALLET_TAG, GIG_RACK_TAG, GIG_TAG, GigBalance, Interaction,
    Registry, gig_steps,
};
use city_core::rules::{Effect, GigStep};
use city_core::{AgentId, FlowCategory, ItemId, Money, ObjectId, PlaceId, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Ab dieser Stunde hängen die Jobs des Tages, nach der Tagesplanung.
pub const POSTED_HOUR: u64 = 4;

/// Lohn, Umfang und Frist aus `balance.ron`, nicht im Hash.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct GigRules(pub GigBalance);

impl GigRules {
    pub fn from_registry(registry: &Registry) -> Self {
        Self(registry.balance.gigs)
    }
}

/// Art eines Gelegenheitsjobs. Nur anhängen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GigKind {
    Crates,
    Repair,
    /// Vertretung (Notiz 0094). Steht nie in [`GigBoard::taken`]: Sie gehört zum Betrieb
    /// (`business::substitute`).
    Shift,
}

/// Was aushängt und was davon dem Spieler gehört. Gehört zum Zustand.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GigBoard {
    /// Spieltag, für den zuletzt ausgehängt wurde.
    pub(crate) day: Option<u64>,
    pub(crate) crates: Option<CrateGig>,
    /// Der Mangel, um den es geht.
    pub(crate) repair: Option<DefectId>,
    /// Der angenommene Job, höchstens einer.
    pub(crate) taken: Option<GigKind>,
    /// Offene Mängel, die er angenommen und nicht behoben hat. Sie hängen nicht mehr aus:
    /// Jede Annahme zieht den Auftrag des Handwerkers zurück, sonst käme der nie dran.
    pub(crate) passed: BTreeSet<DefectId>,
}

/// Kisten von der Palette ins Regal eines Ladens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrateGig {
    pub(crate) pallet: ObjectId,
    pub(crate) rack: ObjectId,
}

impl GigBoard {
    /// Schreibt nichts, solange nie etwas aushing: Läufe ohne Spieler behalten ihren Hash.
    pub(crate) fn hash_into(&self, h: &mut StateHasher) {
        if *self == Self::default() {
            return;
        }
        h.write_str("gigs");
        h.write_u64(self.day.map_or(0, |day| day + 1));
        h.write_u64(u64::from(self.crates.is_some()));
        if let Some(CrateGig { pallet, rack }) = self.crates {
            h.write_u64(u64::from(pallet.raw()));
            h.write_u64(u64::from(rack.raw()));
        }
        h.write_u64(self.repair.map_or(0, |defect| u64::from(defect.0) + 1));
        h.write_u64(match self.taken {
            None => 0,
            Some(GigKind::Crates) => 1,
            Some(GigKind::Repair) => 2,
            Some(GigKind::Shift) => 3,
        });
        h.write_u64(self.passed.len() as u64);
        for defect in &self.passed {
            h.write_u64(u64::from(defect.0));
        }
    }
}

/// Die Schritte, die der Akteur gerade tun darf.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GigRights(u8);

impl GigRights {
    pub fn allows(self, step: GigStep) -> bool {
        self.0 & (1 << step as u8) != 0
    }

    fn with(mut self, step: GigStep) -> Self {
        self.0 |= 1 << step as u8;
        self
    }
}

/// Zählt ein Objekt dieses Typs nur mit Spieler zum Zustand ([`GIG_TAG`])? Ohne ihn ändert
/// es sich nie, und niemand sonst benutzt es.
pub(crate) fn only_with_player(world: &World, type_id: &str) -> bool {
    let types = &world.resource::<ObjectCatalog>().objects;
    types
        .get(type_id)
        .is_some_and(|t| t.tags.iter().any(|tag| tag == GIG_TAG))
}

/// Der lebende Spieler.
fn living(world: &World) -> Option<(AgentId, Entity)> {
    let id = world.get_resource::<Player>()?.id;
    let &entity = world.resource::<AgentIndex>().0.get(&id)?;
    Some((id, entity))
}

/// Ist das der Spieler? Dann das Brett.
fn board_of(world: &World, agent: AgentId) -> Option<&GigBoard> {
    let player = world.get_resource::<Player>()?;
    (player.id == agent).then(|| world.resource::<GigBoard>())
}

/// Was `agent` von den Gelegenheitsjobs gerade darf. Wer angenommen hat, darf auch dann
/// ablegen, wenn er noch keine Kiste hat: Die Schätzung plant beides zusammen, und ohne
/// Kiste scheitert der Warenplan.
pub(crate) fn rights(world: &World, agent: AgentId) -> GigRights {
    let none = GigRights::default();
    let Some(board) = board_of(world, agent) else {
        return none;
    };
    if shift_taken(world) {
        return none.with(GigStep::GiveBack);
    }
    match board.taken {
        Some(GigKind::Crates) => none
            .with(GigStep::GiveBack)
            .with(GigStep::PickUp)
            .with(GigStep::Drop),
        Some(GigKind::Repair) => none.with(GigStep::GiveBack).with(GigStep::Repair),
        Some(GigKind::Shift) => none,
        None => {
            let mut rights = none;
            if board.crates.is_some() {
                rights = rights.with(GigStep::TakeCrates);
            }
            if board.repair.is_some_and(|defect| is_open(world, defect)) {
                rights = rights.with(GigStep::TakeRepair);
            }
            if shift_offer(world).is_some() {
                rights = rights.with(GigStep::TakeShift);
            }
            rights
        }
    }
}

/// Hat der Spieler eine Vertretung übernommen?
fn shift_taken(world: &World) -> bool {
    living(world).is_some_and(|(_, entity)| substitute::stint_of(world, entity).is_some())
}

/// Vertretung, die für den Spieler aushängt. Wer eine Stelle oder schon
/// eine Schicht hat, bekommt keine.
fn shift_offer(world: &World) -> Option<Offer> {
    let (_, entity) = living(world)?;
    if job::has_post(world, entity) || shift_taken(world) {
        return None;
    }
    substitute::offer(world, &players_district(world)?)
}

/// Schritt, mit dem ein Task des Autopilots beginnt; ohne das Recht dazu ist er kein
/// Kandidat (`tasks.ron`).
pub(crate) fn first_step(task: &str) -> Option<GigStep> {
    match task {
        "gig.fetch_crates" => Some(GigStep::TakeCrates),
        "gig.fetch_repair" => Some(GigStep::TakeRepair),
        "gig.carry_crate" => Some(GigStep::PickUp),
        "gig.do_repair" => Some(GigStep::Repair),
        _ => None,
    }
}

/// Wäre der Laden schon zu, wenn die Kiste um `end` im Regal steht? Dann fängt der Autopilot sie
/// nicht mehr an, sonst stünde er nach Ladenschluss im Lager (Notiz 0107).
pub(crate) fn too_late(world: &World, agent: AgentId, task: &str, end: SimTime) -> bool {
    if first_step(task) != Some(GigStep::PickUp) {
        return false;
    }
    let hours = &world.resource::<CustomerHoursView>().0;
    // Das Lager selbst hat keine Zeiten, es zählt der Verkaufsraum derselben Einheit.
    let unit = work_place(world, agent).and_then(|rack| hours.unit_of.get(&rack));
    let open = |&room: &PlaceId| hours.admits(room, end, Some(room), AccessPurpose::Activity);
    unit.is_some_and(|unit| {
        let mut rooms = hours.windows.keys();
        !rooms.any(|room| hours.unit_of.get(room) == Some(unit) && open(room) == Some(true))
    })
}

/// Geht es um einen Gelegenheitsjob?
pub(crate) fn concerns(interaction: &Interaction) -> bool {
    gig_steps(interaction).next().is_some()
}

/// Dauert `interaction` für `entity` nur einen Tick? Kisten nimmt und stellt der Spieler von
/// Hand sofort (Notiz 0066), die Arbeit ist der Weg. Der Autopilot braucht so lange, wie im
/// Content steht.
pub(crate) fn is_instant(world: &World, entity: Entity, interaction: &Interaction) -> bool {
    let crate_step = |step| matches!(step, GigStep::PickUp | GigStep::Drop);
    gig_steps(interaction).any(crate_step) && by_hand(world, entity)
}

/// Zeigt die Ansicht ihm `interaction`? Ohne Job sieht er am Brett beide Arten, auch wenn
/// eine heute nicht aushängt, und an der vollen Palette, dass es dafür einen Job gibt. Alles
/// Übrige gibt es nur mit dem Job, für den es ist.
pub(super) fn offers(world: &World, agent: AgentId, interaction: &Interaction) -> bool {
    let board = board_of(world, agent);
    let free = board.is_some_and(|board| board.taken.is_none()) && !shift_taken(world);
    gig_steps(interaction).all(|step| match step {
        GigStep::TakeCrates | GigStep::TakeRepair => free,
        // An der vollen Palette steht auch ohne Job, wofür sie da ist.
        GigStep::PickUp if world.resource::<GigBoard>().crates.is_some() => true,
        step => rights(world, agent).allows(step),
    })
}

/// Kann ein Aushang für diesen Mangel angenommen werden? Er ist gemeldet, der Eigentümer will
/// ihn beheben und kann den Lohn zahlen, und noch ist kein Handwerker zugeteilt.
fn is_open(world: &World, defect: DefectId) -> bool {
    let defects = world.resource::<Defects>();
    let Some(defect) = defects.open.get(&defect) else {
        return false;
    };
    is_free(world, defect)
}

fn is_free(world: &World, defect: &Defect) -> bool {
    // Ohne Frist lässt der Eigentümer nie etwas machen, auch nicht vom Spieler.
    let ordered = defect.report.as_ref().and_then(|r| r.deadline).is_some();
    let Some(owner) = defect.owner.as_ref().filter(|_| ordered) else {
        return false;
    };
    // In seinem eigenen Haus zahlte er sich selbst (Notiz 0093).
    if matches!(owner, AccountId::Household(_)) {
        return false;
    }
    let jobs = world.resource::<CraftJobs>();
    let mut committed = jobs.committed(owner);
    if let Some(job) = jobs.for_object(defect.object) {
        if job.origin != JobOrigin::OwnerPolicy || job.status != JobStatus::Queued {
            return false;
        }
        // Den zieht er bei der Annahme zurück.
        committed -= job.price.total();
    }
    let balance = world.resource::<Ledger>().balance(owner);
    balance.is_some_and(|balance| balance - committed >= world.resource::<GigRules>().0.wage)
}

/// Der Mangel, dessen Reparatur der Spieler angenommen hat.
fn taken_defect(world: &World) -> Option<&Defect> {
    let board = world.get_resource::<GigBoard>()?;
    let defect = board
        .repair
        .filter(|_| board.taken == Some(GigKind::Repair))?;
    world.resource::<Defects>().open.get(&defect)
}

/// Objekt, das `agent` als Gelegenheitsjob repariert: `MayModify`, wie beim Auftrag eines
/// Handwerkers (`craft::commission_of`).
pub(crate) fn repair_object(world: &World, agent: AgentId) -> Option<(ObjectId, PlaceId)> {
    board_of(world, agent)?;
    taken_defect(world).map(|d| (d.object, d.place))
}

/// Ort, zu dessen Einheit ihm der Job Zutritt gibt: das Lager oder die Wohnung mit dem Mangel.
pub(crate) fn work_place(world: &World, agent: AgentId) -> Option<PlaceId> {
    let board = board_of(world, agent)?;
    match board.taken? {
        GigKind::Crates => place_of_object(world, board.crates?.rack),
        GigKind::Repair => taken_defect(world).map(|d| d.place),
        // Dort hat er Personalrechte (`job::staff_role`).
        GigKind::Shift => None,
    }
}

/// Ort seines Jobs, solange er gerade daran arbeitet. Sonst ist er auch dort Kundschaft wie
/// jeder andere und geht zum Ladenschluss.
pub(crate) fn working_place(world: &World, agent: AgentId) -> Option<PlaceId> {
    let place = work_place(world, agent)?;
    let &entity = world.resource::<AgentIndex>().0.get(&agent)?;
    works_on_gig(world, entity).then_some(place)
}

/// Macht der Spieler diesen Mangel? Dann beauftragt niemand einen Handwerker.
pub(crate) fn is_taken(world: &World, object: ObjectId) -> bool {
    taken_defect(world).is_some_and(|d| d.object == object)
}

/// Lohn, den der Eigentümer `payer` für den angenommenen Job zurückhält.
pub(crate) fn reserved(world: &World, payer: &AccountId) -> Money {
    let own = taken_defect(world).is_some_and(|d| d.owner.as_ref() == Some(payer));
    if own {
        world.resource::<GigRules>().0.wage
    } else {
        Money::ZERO
    }
}

fn place_of_object(world: &World, object: ObjectId) -> Option<PlaceId> {
    let &entity = world.resource::<ObjectIndex>().0.get(&object)?;
    world.get::<SmartObject>(entity).map(|o| o.place)
}

/// Warentyp der Kisten.
fn crate_good(catalog: &GoodsCatalog) -> Option<&str> {
    let mut goods = catalog.goods.values();
    let good = goods.find(|g| g.tags.iter().any(|t| t == GIG_CRATE_TAG))?;
    Some(&good.id)
}

fn is_crate(world: &World, good: &str) -> bool {
    crate_good(world.resource::<GoodsCatalog>()) == Some(good)
}

/// Trägt `agent` eine Kiste?
pub(super) fn carries(world: &World, agent: AgentId) -> bool {
    carried_crate(world, agent).is_some()
}

/// Kiste, die `agent` trägt.
fn carried_crate(world: &World, agent: AgentId) -> Option<ItemId> {
    let mut carried = world.resource::<Items>().carried_by(agent);
    carried
        .find(|(_, item)| is_crate(world, &item.good))
        .map(|(id, _)| id)
}

/// Kisten, die noch nicht im Regal stehen: auf der Palette und in seiner Hand.
fn crates_left(world: &World, agent: AgentId) -> u32 {
    let Some(gig) = world.resource::<GigBoard>().crates else {
        return 0;
    };
    let items = world.resource::<Items>();
    let held = items.in_object(gig.pallet).chain(items.carried_by(agent));
    held.filter(|(_, item)| is_crate(world, &item.good))
        .map(|(_, item)| item.qty)
        .sum()
}

/// Bucht den Lohn, wenn `interaction` den Job zu Ende bringt. Läuft vor allen Änderungen:
/// Kann der Auftraggeber nicht zahlen, bleibt alles, wie es war.
pub(crate) fn pay(
    world: &mut World,
    entity: Entity,
    interaction: &Interaction,
    now: SimTime,
) -> Result<(), BookingError> {
    let Some((id, player)) = living(world) else {
        return Ok(());
    };
    let step = gig_steps(interaction).next().filter(|_| player == entity);
    let from = match step {
        Some(GigStep::Drop) if crates_left(world, id) == 1 => {
            Party::OutsideWorld(FlowCategory::OddJobs)
        }
        Some(GigStep::Repair) => match taken_defect(world).and_then(|d| d.owner.clone()) {
            Some(owner) => Party::Account(owner),
            None => return Ok(()),
        },
        _ => return Ok(()),
    };
    let Some(household) = household_account(world, entity) else {
        return Ok(());
    };
    let wage = world.resource::<GigRules>().0.wage;
    world.resource_scope(|world, mut ledger: Mut<Ledger>| {
        let mut log = world.resource_mut::<Bookings>();
        let to = Party::Account(household);
        post(
            &mut ledger,
            &mut log,
            now,
            from,
            to,
            wage,
            BookingPurpose::Gig,
        )
    })
}

/// Führt den Zustand nach, wenn `interaction` zu Ende gebracht und bezahlt ist.
pub(crate) fn apply_effects(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    interaction: &Interaction,
) {
    let Some(step) = gig_steps(interaction).next() else {
        return;
    };
    let now = world.resource::<Clock>().now;
    let wage = world.resource::<GigRules>().0.wage;
    match step {
        // Währenddessen kann ein Handwerker den Mangel übernommen haben oder die Frist um sein.
        GigStep::TakeShift => match shift_offer(world) {
            Some(offer) if rights(world, id).allows(step) => take_shift(world, id, entity, offer),
            _ => answer(world, entity, PlayerEventKind::GigGone),
        },
        GigStep::TakeCrates | GigStep::TakeRepair => {
            if rights(world, id).allows(step) {
                take(world, entity, step, now);
            } else {
                answer(world, entity, PlayerEventKind::GigGone);
            }
        }
        GigStep::GiveBack if shift_taken(world) => {
            substitute::give_back(world, id, entity);
            answer(world, entity, PlayerEventKind::GigReturned);
        }
        GigStep::GiveBack => {
            put_back(world, id);
            pass(world);
            world.resource_mut::<GigBoard>().taken = None;
            clear_mail(world);
            answer(world, entity, PlayerEventKind::GigReturned);
        }
        GigStep::PickUp => {}
        GigStep::Drop => {
            let left = crates_left(world, id);
            if left > 0 {
                world.resource_mut::<Mailbox>().set_gig_crates(left);
                answer(world, entity, PlayerEventKind::GigCrates { left });
                return;
            }
            let mut board = world.resource_mut::<GigBoard>();
            board.crates = None;
            board.taken = None;
            clear_mail(world);
            answer(world, entity, PlayerEventKind::GigPaid { wage });
        }
        // Mit dem Mangel ist schon der Aushang weg ([`defect_closed`]).
        GigStep::Repair => answer(world, entity, PlayerEventKind::GigPaid { wage }),
    }
}

fn take_shift(world: &mut World, id: AgentId, entity: Entity, offer: Offer) {
    let now = world.resource::<Clock>().now;
    substitute::take(world, id, offer);
    let Some(shift) = substitute::taken(world, entity) else {
        return;
    };
    let ShiftView {
        shop, start, end, ..
    } = shift;
    mailbox::deliver(world, now, MessageKind::GigShift { shop, start, end });
    let work = GigWork::Shift { shop, start, end };
    answer(
        world,
        entity,
        PlayerEventKind::GigTaken { work, until: end },
    );
}

fn take(world: &mut World, entity: Entity, step: GigStep, now: SimTime) {
    let (kind, index) = match step {
        GigStep::TakeCrates => (GigKind::Crates, 0),
        _ => (GigKind::Repair, 1),
    };
    let work = works(world)[index].clone();
    let Some(work) = work else {
        return;
    };
    world.resource_mut::<GigBoard>().taken = Some(kind);
    if let GigWork::Repair { object, .. } = &work {
        crate::craft::withdraw_queued(world, *object, now);
    }
    let until = deadline(world, now);
    let message = match work.clone() {
        GigWork::Crates { shop, left, .. } => MessageKind::GigCrates {
            shop,
            count: left,
            until,
        },
        GigWork::Repair { place, type_id, .. } => MessageKind::GigRepair {
            place,
            type_id,
            until,
        },
        GigWork::Shift { shop, start, end } => MessageKind::GigShift { shop, start, end },
    };
    mailbox::deliver(world, now, message);
    answer(world, entity, PlayerEventKind::GigTaken { work, until });
}

/// Merkt sich die angenommene Reparatur als nicht gemacht und nimmt sie ab.
fn pass(world: &mut World) {
    let mut board = world.resource_mut::<GigBoard>();
    if board.taken == Some(GigKind::Repair)
        && let Some(defect) = board.repair.take()
    {
        board.passed.insert(defect);
    }
}

/// Der Spieler hat ein Haus gekauft: Was er dort für Lohn reparieren wollte, zahlte er jetzt
/// selbst. Der Job ist damit zurückgegeben, und der Handwerker kommt wie immer.
pub(super) fn owner_changed(world: &mut World) {
    let own = taken_defect(world)
        .and_then(|d| d.owner.as_ref())
        .is_some_and(|owner| matches!(owner, AccountId::Household(_)));
    let Some((_, entity)) = living(world).filter(|_| own) else {
        return;
    };
    pass(world);
    world.resource_mut::<GigBoard>().taken = None;
    clear_mail(world);
    answer(world, entity, PlayerEventKind::GigReturned);
}

/// Ohne angenommenen Job gibt es auch keine Post dazu: Sie nennt nur, was noch zu tun ist.
pub(crate) fn clear_mail(world: &mut World) {
    if world.resource::<GigBoard>().taken.is_none() && !shift_taken(world) {
        world.resource_mut::<Mailbox>().forget_gigs();
    }
}

/// Stellt die Kiste, die `agent` trägt, zurück auf die Palette.
pub(crate) fn put_back(world: &mut World, agent: AgentId) -> bool {
    let Some(item) = carried_crate(world, agent) else {
        return false;
    };
    let held = world.resource::<Items>().get(item).expect("eben gefunden");
    let (qty, owner) = (held.qty, held.owner.clone());
    let Some(gig) = world.resource::<GigBoard>().crates else {
        return false;
    };
    let change = ItemChange::Move {
        item,
        qty,
        to: ItemLocation::InObject { object: gig.pallet },
        owner,
        status: ItemStatus::Owned,
    };
    let moved = world.resource_mut::<Items>().apply(&[change]);
    debug_assert!(moved.is_ok(), "Kiste zurück auf die Palette: {moved:?}");
    moved.is_ok()
}

/// Er bricht von Hand ab, ohne gerade etwas zu tun: Die Kiste kommt zurück auf die Palette.
pub(super) fn set_down(world: &mut World, id: AgentId, entity: Entity) {
    if put_back(world, id) {
        answer(world, entity, PlayerEventKind::GigCrateBack);
    }
}

/// Der Autopilot übernimmt. Er fängt eine Kiste immer an der Palette an: Nimmt der Spieler
/// gerade eine, bricht das ab, und trägt er eine, steht sie wieder dort. Nur wenn er sie
/// schon ins Regal stellt, bringt er das zu Ende.
pub(super) fn hand_over(world: &mut World, id: AgentId, entity: Entity) {
    let step = {
        let interactions = &world.resource::<ObjectCatalog>().interactions;
        let active = world.get::<ActiveInteraction>(entity);
        let active = active.and_then(|a| interactions.get(&a.interaction_id));
        active.and_then(|i| gig_steps(i).next())
    };
    if step == Some(GigStep::PickUp) {
        interact::abort(world, id, entity, AbortReason::PlayerAborted);
    }
    if step != Some(GigStep::Drop) {
        set_down(world, id, entity);
    }
}

/// Hängt morgens aus und nimmt zur Frist ab. Läuft in `SimSet::Periodic`, nach der
/// Instandhaltung: Der Aushang sieht die Aufträge dieses Takts.
pub(crate) fn gig_tick(world: &mut World) {
    let now = world.resource::<Clock>().now;
    if living(world).is_none() || !now.is_aligned(SimTime::NEEDS_PERIOD) {
        return;
    }
    if now >= deadline(world, now) {
        expire(world, now);
    } else {
        post_day(world, now);
    }
}

/// Heutige Frist.
fn deadline(world: &World, now: SimTime) -> SimTime {
    let hour = u64::from(world.resource::<GigRules>().0.until_hour);
    SimTime(now.day() * SimTime::TICKS_PER_DAY + hour * SimTime::TICKS_PER_HOUR)
}

/// Hängt die Jobs von heute aus, einmal je Tag. Zieht der Spieler tagsüber ein oder kennt ein
/// alter Speicherstand das Brett noch nicht, hängen sie ab dann.
pub(crate) fn post_day(world: &mut World, now: SimTime) {
    let day = now.day();
    let morning = now.ticks() % SimTime::TICKS_PER_DAY >= POSTED_HOUR * SimTime::TICKS_PER_HOUR;
    if !morning || now >= deadline(world, now) || world.resource::<GigBoard>().day == Some(day) {
        return;
    }
    world.resource_mut::<GigBoard>().day = Some(day);
    let repair = find_repair(world);
    world.resource_mut::<GigBoard>().repair = repair;
    let Some((gig, change)) = find_crates(world, now) else {
        return;
    };
    let created = world.resource_mut::<Items>().apply(&[change]);
    debug_assert!(created.is_ok(), "Kisten auf die Palette: {created:?}");
    if created.is_ok() {
        world.resource_mut::<GigBoard>().crates = Some(gig);
    }
}

/// Kisten für den Laden im Viertel des Spielers, der ein Regal dafür und heute geöffnet hat.
fn find_crates(world: &World, now: SimTime) -> Option<(CrateGig, ItemChange)> {
    let pallet = find_object(world, GIG_PALLET_TAG)?;
    let rack = find_object(world, GIG_RACK_TAG)?;
    let place = place_of_object(world, rack)?;
    let directory = world.resource::<AccountDirectory>();
    let shop = directory.business_by_place.get(&place)?.clone();
    let places = world.resource::<PlaceIndex>();
    let unit = places.places_in_unit(place);
    let mut hours = (unit.iter()).filter_map(|&p| places.meta(p)?.opening_hours.as_ref());
    if !hours.any(|h| h.days.is_empty() || h.days.contains(&now.weekday())) {
        return None;
    }
    let change = ItemChange::Create {
        good: crate_good(world.resource::<GoodsCatalog>())?.to_owned(),
        qty: world.resource::<GigRules>().0.crates,
        owner: Some(shop),
        status: ItemStatus::Owned,
        at: ItemLocation::InObject { object: pallet },
        reason: CreateReason::Delivery,
    };
    Some((CrateGig { pallet, rack }, change))
}

/// Erstes Objekt im Viertel des Spielers mit diesem Tag, nach `ObjectId`.
fn find_object(world: &World, tag: &str) -> Option<ObjectId> {
    let district = players_district(world)?;
    let types = &world.resource::<ObjectCatalog>().objects;
    let places = world.resource::<PlaceIndex>();
    let mut objects = world.resource::<ObjectIndex>().0.iter();
    objects.find_map(|(&id, &entity)| {
        let object = world.get::<SmartObject>(entity)?;
        let tagged = types.get(&object.type_id)?.tags.iter().any(|t| t == tag);
        (tagged && places.district_id(object.place) == Some(&*district)).then_some(id)
    })
}

fn players_district(world: &World) -> Option<String> {
    let household = super::household_of_player(world)?;
    let households = &world.resource::<crate::population::Households>().0;
    Some(households.get(&household)?.district.clone())
}

/// Der älteste offene Mangel, den er beheben kann: an einem Objekt mit `Gig(Repair)`, nicht in
/// seiner eigenen Wohnung.
fn find_repair(world: &World) -> Option<DefectId> {
    let district = players_district(world)?;
    let catalog = world.resource::<ObjectCatalog>();
    let places = world.resource::<PlaceIndex>();
    let repairable = |type_id: &str| {
        let interactions = catalog.objects.get(type_id).map(|o| &o.interactions);
        let mut offered = interactions.into_iter().flatten();
        offered.any(|id| {
            let interaction = catalog.interactions.get(id);
            interaction.is_some_and(|i| i.effects.contains(&Effect::Gig(GigStep::Repair)))
        })
    };
    let open = &world.resource::<Defects>().open;
    let passed = &world.resource::<GigBoard>().passed;
    let found = open.values().find(|d| {
        !passed.contains(&d.id)
            && repairable(&d.type_id)
            && places.district_id(d.place) == Some(&*district)
            && !lives_at(world, d.place)
            && is_free(world, d)
    });
    found.map(|d| d.id)
}

/// Nimmt alles ab. Was er gerade für den Job tut, bricht ab; die Kisten holt der Großhandel
/// wieder ab, auch die im Regal. Eine nicht erledigte Reparatur macht wieder der Handwerker:
/// `craft::owner_orders` sieht den Mangel im nächsten Takt.
fn expire(world: &mut World, now: SimTime) {
    let Some((id, entity)) = living(world) else {
        return;
    };
    let taken = world.resource::<GigBoard>().taken;
    if taken.is_some() && works_on_gig(world, entity) {
        interact::abort(world, id, entity, AbortReason::OrderCancelled);
    }
    pass(world);
    clear(world, DepartReason::Wholesale);
    if let Some(kind) = taken {
        debug_assert_eq!(now.ticks() % SimTime::TICKS_PER_HOUR, 0);
        answer(world, entity, PlayerEventKind::GigExpired { kind });
    }
}

/// Tut er gerade etwas für den Job, von Hand oder im Autopilot?
fn works_on_gig(world: &World, entity: Entity) -> bool {
    let interactions = &world.resource::<ObjectCatalog>().interactions;
    world.get::<CurrentTask>(entity).is_some_and(|task| {
        first_step(&task.task_id).is_some() || interactions.get(&task.task_id).is_some_and(concerns)
    })
}

/// Leert das Brett bis auf den Tag und die liegen gelassenen Mängel und bringt alle Kisten aus der Welt, wo sie auch sind.
fn clear(world: &mut World, reason: DepartReason) {
    let crates: Vec<ItemChange> = {
        let items = world.resource::<Items>().iter();
        items
            .filter(|(_, item)| is_crate(world, &item.good))
            .map(|(item, _)| ItemChange::Depart { item, reason })
            .collect()
    };
    let gone = world.resource_mut::<Items>().apply(&crates);
    debug_assert!(gone.is_ok(), "Abgang der Kisten: {gone:?}");
    let mut board = world.resource_mut::<GigBoard>();
    let empty = GigBoard {
        day: board.day,
        passed: board.passed.clone(),
        ..GigBoard::default()
    };
    board.set_if_neq(empty);
    clear_mail(world);
}

/// Der Spieler zieht weg: Die Kisten bleiben beim Laden und sind damit erledigt.
pub(crate) fn on_agent_removed(world: &mut World, agent: AgentId) {
    if board_of(world, agent).is_some() {
        clear(world, DepartReason::Wholesale);
    }
}

/// Der Mangel ist behoben oder mit seinem Objekt verschwunden.
pub(crate) fn defect_closed(world: &mut World, defect: DefectId) {
    let board = world.resource::<GigBoard>();
    if board.repair != Some(defect) && !board.passed.contains(&defect) {
        return;
    }
    let mut board = world.resource_mut::<GigBoard>();
    board.passed.remove(&defect);
    if board.repair == Some(defect) {
        board.repair = None;
        board.taken = board.taken.filter(|&kind| kind != GigKind::Repair);
        clear_mail(world);
    }
}

/// Palette oder Regal stehen nicht mehr im Content: Der Kistenjob fällt weg.
pub(crate) fn forget_objects(world: &mut World, lost: impl Fn(ObjectId) -> bool) {
    let Some(gig) = world.resource::<GigBoard>().crates else {
        return;
    };
    if !lost(gig.pallet) && !lost(gig.rack) {
        return;
    }
    let repair = world.resource::<GigBoard>().repair;
    let taken = world.resource::<GigBoard>().taken;
    clear(world, DepartReason::ObjectRemoved);
    let mut board = world.resource_mut::<GigBoard>();
    board.repair = repair;
    board.taken = taken.filter(|&kind| kind == GigKind::Repair);
    if board.taken.is_none() {
        clear_mail(world);
    }
}

/// Worum es bei einem Aushang geht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GigWork {
    /// Noch `left` von `total` Kisten von der Palette ins Regal am Ort `shop`.
    Crates {
        pallet: ObjectId,
        shop: PlaceId,
        left: u32,
        total: u32,
    },
    /// Das Objekt vom Typ `type_id` am Ort `place` reparieren.
    Repair {
        object: ObjectId,
        type_id: String,
        place: PlaceId,
    },
    /// Eine Schicht von `start` bis `end` im Laden `shop` vertreten (Notiz 0094).
    Shift {
        shop: PlaceId,
        start: SimTime,
        end: SimTime,
    },
}

/// Ein Aushang, wie ihn die Ansicht liest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GigView {
    pub work: GigWork,
    pub wage: Money,
    pub until: SimTime,
    /// Der Spieler hat ihn angenommen.
    pub taken: bool,
}

/// Kistenjob und Reparatur, soweit sie aushängen oder angenommen sind.
fn works(world: &World) -> [Option<GigWork>; 2] {
    let Some((id, _)) = living(world) else {
        return [None, None];
    };
    let board = world.resource::<GigBoard>();
    let crates = board.crates.and_then(|gig| {
        Some(GigWork::Crates {
            pallet: gig.pallet,
            shop: place_of_object(world, gig.rack)?,
            left: crates_left(world, id),
            total: world.resource::<GigRules>().0.crates,
        })
    });
    let taken = board.taken == Some(GigKind::Repair);
    let defect = board.repair.filter(|&d| taken || is_open(world, d));
    let defect = defect.and_then(|d| world.resource::<Defects>().open.get(&d));
    let repair = defect.map(|d| GigWork::Repair {
        object: d.object,
        type_id: d.type_id.clone(),
        place: d.place,
    });
    [crates, repair]
}

impl SimWorld {
    /// Was am Schwarzen Brett hängt, dazu der angenommene Job; zuletzt eine Vertretung.
    pub fn player_gigs(&self) -> Vec<GigView> {
        let world = self.world();
        let taken = world.resource::<GigBoard>().taken;
        let until = deadline(world, self.now());
        let wage = world.resource::<GigRules>().0.wage;
        let kinds = [GigKind::Crates, GigKind::Repair];
        let posted = works(world).into_iter().zip(kinds);
        let own = living(world).and_then(|(_, entity)| substitute::taken(world, entity));
        let shift = own.or_else(|| shift_offer(world)?.view(world));
        let shift = shift.map(|s| GigView {
            work: GigWork::Shift {
                shop: s.shop,
                start: s.start,
                end: s.end,
            },
            wage: s.wage,
            until: if own.is_some() { s.end } else { s.until },
            taken: own.is_some(),
        });
        posted
            .filter_map(|(work, kind)| {
                Some(GigView {
                    work: work?,
                    wage,
                    until,
                    taken: taken == Some(kind),
                })
            })
            .chain(shift)
            .collect()
    }

    /// Trägt der Spieler eine Kiste des Kistenjobs?
    pub fn player_carries_crate(&self) -> bool {
        let player = self.player();
        player.is_some_and(|id| carries(self.world(), id))
    }
}

/// Volles Brett mit angenommener Reparatur und Post zu beiden Arten, für Rundreisen.
#[cfg(test)]
pub(crate) fn fill(world: &mut World, now: SimTime) {
    let &repair = (world.resource::<Defects>().open.keys().next()).expect("ein offener Mangel");
    let object = |tag| find_object(world, tag).unwrap();
    let crates = CrateGig {
        pallet: object(GIG_PALLET_TAG),
        rack: object(GIG_RACK_TAG),
    };
    world.insert_resource(GigBoard {
        day: Some(now.day()),
        crates: Some(crates),
        repair: Some(repair),
        taken: Some(GigKind::Repair),
        passed: BTreeSet::from([DefectId(u32::MAX)]),
    });
    let place = world.resource::<Defects>().open[&repair].place;
    let until = now + SimTime::TICKS_PER_HOUR;
    let type_id = "faucet".to_owned();
    for kind in [
        MessageKind::GigCrates {
            shop: place_of_object(world, crates.rack).unwrap(),
            count: 6,
            until,
        },
        MessageKind::GigRepair {
            place,
            type_id,
            until,
        },
    ] {
        mailbox::deliver(world, now, kind);
    }
}

#[cfg(test)]
mod tests;
