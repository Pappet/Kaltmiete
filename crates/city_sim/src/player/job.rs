//! Feste Stelle des Spielers (Issue #168, Notiz 0063): Bewerbung, Schichten, Lohn,
//! Verwarnungen und Kündigung.
//!
//! Was es zu tun gibt, steht als [`OpeningDef`] am Betrieb; Schichten, Aufgaben und Lohn
//! kommen aus der Rolle dazu. Mit der Stelle bekommt er [`Role`] und [`DayPlans`] wie ein
//! Bewohner: Autopilot, Wecker und Krankmeldung rechnen damit ohne Sonderregel.
//!
//! Zwei Dinge sind anders. Personalrechte hat er nur um seine Schicht herum
//! ([`staff_role`]), denn er hat keinen Schlüssel. Und der Betrieb verlässt sich nicht auf
//! ihn: In `BusinessStaff` steht er nicht, mit ihm und ohne ihn gelten dieselben Zeiten.
//!
//! Wen er in der Schicht an der Kasse bedient, zählt [`served`] mit; daraus wird ein Bonus auf
//! den Lohn der Schicht ([`bonus`], Notiz 0076).
//!
//! Solange er nie eine Stelle hatte, fehlt [`Employment`], und kein Hash ändert sich.

use super::interact::{PlayerEvent, PlayerEventKind, PlayerEvents};
use super::lapse::LapseRules;
use super::mailbox::{self, MessageKind};
use super::{Player, autopilot, by_hand, is_player, place_of, shop};
use crate::ai::{PlaceIndex, agent_role};
use crate::business::substitute::stint_of;
use crate::business::{BusinessCatalog, shift_over};
use crate::components::Agent;
use crate::day_plan::{DayPlanTracker, DayPlans, Role, RoleCatalog, generate_day_plan};
use crate::determinism::StateHasher;
use crate::economy::{AccountDirectory, AccountId};
use crate::goods::{CarryCapacity, ItemRules};
use crate::objects::{InteractionError, ObjectsByPlace, SmartObject};
use crate::scheduler::AgentIndex;
use crate::status::on_sick_leave;
use crate::world::{Clock, SimWorld, WorldSeed};
use bevy_ecs::prelude::*;
use city_content::{Interaction, OpeningDef, RoleDef};
use city_core::rules::Effect;
use city_core::{AgentId, Money, ObjectId, PlaceId, SimTime, Weekday};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Task, mit dem der Autopilot sich bewirbt (`tasks.ron`).
pub(crate) const SEEK_TASK: &str = "job.seek";

/// Qualität in Promille, wenn eine Bezahlung von selbst lief. Weniger zählt keine: Selbst zu
/// kassieren ist nie schlechter.
pub const AUTO_QUALITY: u16 = 500;

/// Kein Objekt: Antworten zur Schicht hängen an keinem.
pub const NO_OBJECT: ObjectId = ObjectId(0);

/// Was der Spieler mit Arbeitgebern hat. Gehört zum Zustand und bleibt nach dem Ende einer
/// Stelle: Lohn, Verwarnungen und Sperrfrist gelten weiter.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Employment {
    /// Seine Stelle, höchstens eine.
    pub(crate) post: Option<Post>,
    pub(crate) records: BTreeMap<AccountId, Record>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Post {
    pub(crate) business: AccountId,
    /// Spieltag, ab dem er Schichten hat.
    pub(crate) first_day: u64,
    /// Die laufende Schicht.
    pub(crate) shift: Option<Shift>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shift {
    pub(crate) start: SimTime,
    pub(crate) end: SimTime,
    /// Seit wann er da ist.
    pub(crate) since: Option<SimTime>,
    /// Ticks, die er davor schon da war.
    pub(crate) worked: u64,
    /// Bezahlungen, die er an der Kasse zu Ende gebracht hat, auch automatisch.
    #[serde(default)]
    pub(crate) served: u32,
    /// Summe ihrer Qualität in Promille ([`rated`]).
    #[serde(default)]
    pub(crate) quality: u64,
}

/// Was bei einem Betrieb offen ist.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    /// Lohn bis zum nächsten Zahltag.
    pub(crate) owed: Money,
    pub(crate) warnings: u8,
    /// Vorher nimmt der Betrieb keine Bewerbung an.
    pub(crate) rehire_at: Option<SimTime>,
}

impl Employment {
    pub(crate) fn hash_into(&self, h: &mut StateHasher) {
        let time = |h: &mut StateHasher, at: Option<SimTime>| {
            h.write_u64(at.map_or(0, |at| at.ticks() + 1));
        };
        h.write_str("employment");
        h.write_u64(u64::from(self.post.is_some()));
        if let Some(post) = &self.post {
            post.business.hash_into(h);
            h.write_u64(post.first_day);
            h.write_u64(u64::from(post.shift.is_some()));
            if let Some(shift) = post.shift {
                h.write_u64(shift.start.ticks());
                h.write_u64(shift.end.ticks());
                time(h, shift.since);
                h.write_u64(shift.worked);
                if shift.served > 0 {
                    h.write_str("served");
                    h.write_u64(u64::from(shift.served));
                    h.write_u64(shift.quality);
                }
            }
        }
        h.write_u64(self.records.len() as u64);
        for (business, record) in &self.records {
            business.hash_into(h);
            h.write_u64(record.owed.cents() as u64);
            h.write_u64(u64::from(record.warnings));
            time(h, record.rehire_at);
        }
    }
}

/// Seine Stelle; `None` auch für jeden Bewohner.
fn post(world: &World, entity: Entity) -> Option<&Post> {
    world.get::<Employment>(entity)?.post.as_ref()
}

/// Kommt seine [`Role`] aus einer Stelle? Dann rechnet der Betrieb nicht mit ihm.
pub(crate) fn has_post(world: &World, entity: Entity) -> bool {
    post(world, entity).is_some()
}

/// Seine Schicht am Spieltag `day`, von Beginn bis Ende; an einem Krankheitstag keine. Rechte
/// und Lohn fragen hier. Autopilot und Zeitraffer lesen den Tagesplan aus derselben Rolle.
fn shift_on(world: &World, entity: Entity, day: u64) -> Option<(SimTime, SimTime)> {
    let first_day = post(world, entity)?.first_day;
    let (_, role) = agent_role(world, entity)?;
    (day >= first_day && !on_sick_leave(world, entity, day))
        .then(|| shift_of(role, day))
        .flatten()
}

pub(crate) fn shift_of(role: &RoleDef, day: u64) -> Option<(SimTime, SimTime)> {
    let shift = role.shift_for(Weekday::from_day_index(day))?;
    let at = |minute: u16| SimTime::at(day, 0, 0) + u64::from(minute) * SimTime::TICKS_PER_MINUTE;
    Some((at(shift.start_minute), at(shift.end_minute)))
}

/// Erster Schichtbeginn ab Spieltag `day`. In jeder Woche gibt es eine.
fn first_shift(role: &RoleDef, day: u64) -> Option<SimTime> {
    (day..day + 7).find_map(|day| Some(shift_of(role, day)?.0))
}

/// Die Rolle, soweit sie **jetzt** Personalrechte gibt: die eine Regel für Türen, Theken
/// und Aktionswahl. Bei Bewohnern gilt sie immer, beim Spieler ab `shift_lead_minutes` vor
/// der Schicht bis zu ihrem Ende. Von Hand ist er mit unbezahlter Ware Kunde.
///
/// Was er tun soll und wann er losgeht, fragt weiter [`agent_role`].
pub(crate) fn staff_role(world: &World, entity: Entity) -> Option<(&Role, &RoleDef)> {
    let role = agent_role(world, entity)?;
    let now = world.resource::<Clock>().now;
    let lead = world.resource::<LapseRules>().shift_lead;
    // Als Vertretung ebenso; sie endet, wenn er fertig ist.
    if is_player(world, entity)
        && let Some(stint) = stint_of(world, entity)
    {
        let on_time = now.ticks() + lead >= stint.start.ticks();
        return (on_time && !is_customer(world, entity)).then_some(role);
    }
    if !has_post(world, entity) {
        return Some(role);
    }
    let (start, end) = shift_on(world, entity, now.day())?;
    let on_time = now.ticks() + lead >= start.ticks() && now < end;
    (on_time && !is_customer(world, entity)).then_some(role)
}

/// Von Hand mit unbezahlter Ware ist er Kunde, auch wo er sonst Personal ist.
pub(super) fn is_customer(world: &World, entity: Entity) -> bool {
    by_hand(world, entity)
        && world
            .get::<Agent>(entity)
            .is_some_and(|a| shop::carries_unpaid(world, a.id))
}

/// Die Kasse, die die Bäcker um seine Schicht herum für ihn freihalten: die erste seines
/// Betriebs, nur im Autopilot. Sonst stünden sie an allen Theken, und er fände keine Arbeit.
/// Kommt ein Kunde, bedienen sie auch dort. Von Hand löst er sie selbst ab
/// ([`super::till::relieves`]).
pub(crate) fn kept_counter(world: &World) -> Option<(AgentId, ObjectId)> {
    let player = world.get_resource::<Player>()?;
    if !has_post(world, player.entity) || by_hand(world, player.entity) {
        return None;
    }
    let (role, _) = staff_role(world, player.entity)?;
    let places = world
        .resource::<PlaceIndex>()
        .places_in_unit(role.workplace?);
    let objects = &world.resource::<ObjectsByPlace>().0;
    let tills = places
        .iter()
        .filter_map(|p| objects.get(p))
        .flatten()
        .map(|&(id, _)| id)
        .filter(|&id| super::till::pays_at(world, id).is_some());
    Some((player.id, tills.min()?))
}

/// Die offene Stelle des Betriebs, zu dem `place` gehört.
fn opening_at(world: &World, place: PlaceId) -> Option<(&AccountId, &OpeningDef)> {
    let directory = world.resource::<AccountDirectory>();
    let account = directory.business_by_place.get(&place)?;
    Some((account, opening_of(world, account)?))
}

fn opening_of<'w>(world: &'w World, business: &AccountId) -> Option<&'w OpeningDef> {
    let spec = world.resource::<BusinessCatalog>().0.get(business)?;
    spec.def.openings.first()
}

/// Was eine Interaktion mit der Stelle macht.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Apply,
    Quit,
}

fn step_of(interaction: &Interaction) -> Option<Step> {
    interaction.effects.iter().find_map(|e| match e {
        Effect::ApplyForJob => Some(Step::Apply),
        Effect::QuitJob => Some(Step::Quit),
        _ => None,
    })
}

/// Geht es um eine Stelle?
pub(crate) fn concerns(interaction: &Interaction) -> bool {
    step_of(interaction).is_some()
}

/// Gibt es `interaction` am Ort `place` für ihn? Bewerben kann er sich, wo es eine Stelle
/// gibt und er keine hat; kündigen, wo er sie hat. Alles andere betrifft das nicht.
pub(super) fn offers(
    world: &World,
    player: Entity,
    place: PlaceId,
    interaction: &Interaction,
) -> bool {
    let Some(step) = step_of(interaction) else {
        return true;
    };
    let own = post(world, player).map(|p| &p.business);
    opening_at(world, place).is_some_and(|(business, _)| match step {
        // Erst die Vertretung, dann die Stelle: Er kann nur eine Schicht zugleich haben.
        Step::Apply => own.is_none() && stint_of(world, player).is_none(),
        Step::Quit => own == Some(business),
    })
}

/// Nimmt der Betrieb an `place` seine Bewerbung noch nicht wieder an?
pub(super) fn refused(
    world: &World,
    player: Entity,
    place: PlaceId,
    interaction: &Interaction,
) -> Result<(), InteractionError> {
    if step_of(interaction) != Some(Step::Apply) {
        return Ok(());
    }
    let record = opening_at(world, place)
        .and_then(|(business, _)| world.get::<Employment>(player)?.records.get(business));
    let now = world.resource::<Clock>().now;
    match record.and_then(|r| r.rehire_at) {
        Some(until) if now < until => Err(InteractionError::NotHiring { until }),
        _ => Ok(()),
    }
}

/// Sucht der Agent Arbeit? Nur der Spieler im Autopilot, solange er keine Stelle hat.
pub(crate) fn seeks_work(world: &World, id: AgentId) -> bool {
    let player = world.get_resource::<Player>().filter(|p| p.id == id);
    player.is_some_and(|p| {
        !has_post(world, p.entity)
            && stint_of(world, p.entity).is_none()
            && world.get::<autopilot::Autopilot>(p.entity).is_some()
    })
}

/// Bewirbt sich der Autopilot beim Betrieb an `place`? Nicht vor dem Ende einer Sperrfrist,
/// und nie, wo der Spieler selbst gekündigt hat: Das war sein Wille. Zu erkennen ist es am
/// Eintrag ohne Sperrfrist; die setzt eine Kündigung wegen Fehlschichten, und [`hire`]
/// löscht sie. Bewirbt er sich dort von Hand, gilt danach wieder alles. Ohne Sperrfrist endet
/// eine Stelle sonst nur, wenn der Content sie streicht ([`close`]); auch dann sucht er dort
/// nicht mehr, selbst wenn sie wiederkommt.
pub(crate) fn seeks_at(world: &World, id: AgentId, place: PlaceId) -> bool {
    let Some((business, _)) = opening_at(world, place) else {
        return false;
    };
    let now = world.resource::<Clock>().now;
    let player = world.resource::<AgentIndex>().0.get(&id);
    let job = player.and_then(|&entity| world.get::<Employment>(entity));
    let record = job.and_then(|job| job.records.get(business));
    record.is_none_or(|r| r.rehire_at.is_some_and(|until| now >= until))
}

/// Sammelt der Spieler im Autopilot Pfand (Notiz 0081)? Ohne Stelle, wenn ihn auch kein Betrieb
/// nähme: Wer Arbeit bekommen kann, sucht erst die. Mit Stelle nur, solange weniger als
/// `forage_money_below` in der Kasse liegt.
pub(crate) fn forages(world: &World, id: AgentId, money: Option<Money>) -> bool {
    let player = world.get_resource::<Player>().filter(|p| p.id == id);
    let Some(player) = player else {
        return false;
    };
    if has_post(world, player.entity) {
        let below = world.resource::<ItemRules>().0.forage_money_below;
        return money.is_some_and(|money| money < below);
    }
    let directory = world.resource::<AccountDirectory>();
    let mut shops = directory.business_by_place.keys();
    !shops.any(|&place| seeks_at(world, id, place))
}

/// Wendet `ApplyForJob` und `QuitJob` einer zu Ende gebrachten Interaktion an.
pub(crate) fn apply_effects(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    object: Entity,
    interaction: &Interaction,
) {
    let Some(step) = step_of(interaction) else {
        return;
    };
    let Some(place) = world.get::<SmartObject>(object).map(|o| o.place) else {
        return;
    };
    // Die Rollen der Bewohner stehen fest. Und währenddessen hat sich vielleicht etwas
    // geändert, etwa durch den Autopilot.
    if !is_player(world, entity)
        || !offers(world, entity, place, interaction)
        || refused(world, entity, place, interaction).is_err()
    {
        return;
    }
    let now = world.resource::<Clock>().now;
    match step {
        Step::Apply => {
            if let Some((business, first)) = hire(world, id, entity, place, now.day() + 1) {
                mailbox::deliver(world, now, MessageKind::Hired { business, first });
                answer(world, entity, PlayerEventKind::Hired { first });
            }
        }
        Step::Quit => {
            // Kündigen erspart die Verwarnung nicht, sonst bewürbe er sich gleich neu.
            if let Some((shift, ..)) = settle(world, entity, now) {
                absence(world, entity, shift, now);
            }
            dismiss(world, id, entity);
            answer(world, entity, PlayerEventKind::Quit);
        }
    }
}

/// Gibt ihm die Stelle an `place`, mit Schichten ab dem Spieltag `first_day`: heute oder
/// morgen. Liefert Betrieb und Beginn der ersten Schicht; `None`, wenn es dort keine gibt.
pub(super) fn hire(
    world: &mut World,
    id: AgentId,
    entity: Entity,
    place: PlaceId,
    first_day: u64,
) -> Option<(AccountId, SimTime)> {
    let now = world.resource::<Clock>().now;
    let seed = world.resource::<WorldSeed>().0;
    let roles = &world.resource::<RoleCatalog>().roles;
    let (business, opening) = opening_at(world, place)?;
    let (business, role_id) = (business.clone(), opening.role.clone());
    let def = roles.get(&role_id)?.clone();
    let places = world.resource::<PlaceIndex>();
    let is_workplace =
        |p: &PlaceId| places.meta(*p).map(|m| m.kind.as_str()) == def.workplace_kind.as_deref();
    let workplace = places.places_in_unit(place).into_iter().find(is_workplace);
    let mut plans = world.get::<DayPlans>(entity).cloned().unwrap_or_else(|| {
        let idle = roles.get(autopilot::AUTOPILOT_ROLE).unwrap_or(&def);
        DayPlans::from_now(seed, id, now, idle)
    });
    // Den Plan für morgen macht sonst der 04:00-Slot.
    for day in [now.day(), now.day() + 1] {
        if day >= first_day && plans.for_day(day).is_some() {
            plans.insert(generate_day_plan(seed, id, day, &def));
        }
    }
    let capacity = CarryCapacity::for_role(&world.resource::<ItemRules>().0, Some(&def));
    let role = Role { role_id, workplace };
    world.entity_mut(entity).insert((role, plans, capacity));
    world.resource_mut::<DayPlanTracker>().role_agents += 1;

    let mut job = world.get::<Employment>(entity).cloned().unwrap_or_default();
    job.records.entry(business.clone()).or_default().rehire_at = None;
    job.post = Some(Post {
        business: business.clone(),
        first_day,
        shift: None,
    });
    world.entity_mut(entity).insert(job);
    Some((business, first_shift(&def, first_day)?))
}

/// Er hat die Stelle an `place` schon beim Einzug: ab heute, wenn die Schicht noch kommt.
pub(crate) fn start(world: &mut World, id: AgentId, entity: Entity, place: PlaceId) {
    let now = world.resource::<Clock>().now;
    let today = opening_at(world, place)
        .and_then(|(_, o)| world.resource::<RoleCatalog>().roles.get(&o.role))
        .and_then(|role| shift_of(role, now.day()))
        .is_some_and(|(start, _)| now <= start);
    hire(world, id, entity, place, now.day() + u64::from(!today));
}

/// Nimmt ihm die Stelle. Ab jetzt plant er wieder wie ohne.
fn dismiss(world: &mut World, id: AgentId, entity: Entity) {
    if let Some(mut job) = world.get_mut::<Employment>(entity) {
        job.post = None;
    }
    let capacity = CarryCapacity::for_role(&world.resource::<ItemRules>().0, None);
    world.entity_mut(entity).insert(capacity);
    if world.entity_mut(entity).take::<Role>().is_some() {
        world.resource_mut::<DayPlanTracker>().role_agents -= 1;
    }
    if by_hand(world, entity) {
        world.entity_mut(entity).remove::<DayPlans>();
        return;
    }
    let seed = world.resource::<WorldSeed>().0;
    let tomorrow = world.resource::<Clock>().now.day() + 1;
    let idle =
        autopilot::plan_role(world, entity).map(|role| generate_day_plan(seed, id, tomorrow, role));
    if let (Some(idle), Some(mut plans)) = (idle, world.get_mut::<DayPlans>(entity))
        && plans.for_day(tomorrow).is_some()
    {
        plans.insert(idle);
    }
}

/// Lohn für `worked` Ticks: der Anteil an den Schichten der Woche, je Schicht auf den Cent
/// gerundet.
pub(crate) fn wage(role: &RoleDef, worked: u64) -> Money {
    let ticks =
        |day: u64| shift_of(role, day).map_or(0, |(start, end)| end.ticks() - start.ticks());
    let week: u64 = (0..7).map(ticks).sum();
    role.weekly_income()
        .fraction(worked as i64, week.max(1) as i64)
}

/// Was eine Bezahlung in der Schicht zählt, in Promille. `quality` ist das Ergebnis des
/// Spielers, `None` ohne sein Zutun; `work` ist [`crate::status::work_permille`]. Wie lange er
/// brauchte, zählt nicht (Notiz 0066).
pub fn rated(quality: Option<u16>, work: u16) -> u16 {
    let own = quality.map_or(0, |q| u32::from(q.min(1_000)) * u32::from(work) / 1_000);
    AUTO_QUALITY.max(own.min(1_000) as u16)
}

/// Bonus auf `pay`: von nichts bei [`AUTO_QUALITY`] im Mittel gleichmäßig bis `max_percent` bei
/// voller Qualität. Wie viele er bediente, ist gleich.
fn bonus(pay: Money, max_percent: u8, served: u32, quality: u64) -> Money {
    let auto = i64::from(AUTO_QUALITY) * i64::from(served);
    let above = (quality as i64 - auto).max(0);
    let full = (1_000 - i64::from(AUTO_QUALITY)) * i64::from(served) * 100;
    pay.fraction(above * i64::from(max_percent), full.max(1))
}

/// Er hat an `object` eine Bezahlung zu Ende gebracht. In seiner Schicht, im eigenen Betrieb,
/// zählt sie für den Bonus.
pub(crate) fn served(world: &mut World, entity: Entity, object: ObjectId, quality: Option<u16>) {
    let index = &world.resource::<crate::objects::ObjectIndex>().0;
    let place = index
        .get(&object)
        .and_then(|&o| world.get::<SmartObject>(o))
        .map(|o| o.place);
    if !place.is_some_and(|place| works_in(world, entity, place)) {
        return;
    }
    let rated = rated(quality, crate::status::work_permille(world, entity));
    let Some(mut job) = world.get_mut::<Employment>(entity) else {
        return;
    };
    if let Some(shift) = job.post.as_mut().and_then(|p| p.shift.as_mut()) {
        shift.served += 1;
        shift.quality += u64::from(rated);
    }
}

/// Wie es in der laufenden Schicht an der Kasse steht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShiftRating {
    pub served: u32,
    /// Bonus, wenn es so bliebe, in Promille des Lohns.
    pub bonus_permille: u16,
}

/// `None` außerhalb einer Schicht.
pub(super) fn rating(world: &World, entity: Entity) -> Option<ShiftRating> {
    let post = post(world, entity)?;
    let shift = post.shift?;
    let max = opening_of(world, &post.business).map_or(0, |o| o.bonus_percent);
    Some(ShiftRating {
        served: shift.served,
        bonus_permille: bonus(Money(1_000), max, shift.served, shift.quality).cents() as u16,
    })
}

/// Rechnet die laufende Schicht bis `until` ab und beendet sie. Liefert den Lohn und den
/// Bonus darin.
fn settle(world: &mut World, entity: Entity, until: SimTime) -> Option<(Shift, Money, Money)> {
    let (_, role) = agent_role(world, entity)?;
    let role = role.clone();
    let opening = opening_of(world, &post(world, entity)?.business);
    let max_percent = opening.map_or(0, |o| o.bonus_percent);
    let mut job = world.get_mut::<Employment>(entity)?;
    let job = &mut *job;
    let post = job.post.as_mut()?;
    let mut shift = post.shift.take()?;
    if let Some(since) = shift.since.take() {
        shift.worked += until.ticks().saturating_sub(since.ticks());
    }
    let base = wage(&role, shift.worked);
    let bonus = bonus(base, max_percent, shift.served, shift.quality);
    let pay = base + bonus;
    job.records.entry(post.business.clone()).or_default().owed += pay;
    Some((shift, pay, bonus))
}

/// Ist er am Arbeitsort?
fn is_there(world: &World, entity: Entity) -> bool {
    place_of(world, entity).is_some_and(|here| works_in(world, entity, here))
}

/// Gehört `place` zu seinem Arbeitsort? Alle Räume des Betriebs zählen.
fn works_in(world: &World, entity: Entity, place: PlaceId) -> bool {
    let work = world.get::<Role>(entity).and_then(|r| r.workplace);
    work.is_some_and(|work| {
        let unit = world.resource::<PlaceIndex>().places_in_unit(work);
        unit.contains(&place)
    })
}

/// Beginn, Anwesenheit und Ende seiner Schicht. Läuft in `SimSet::Periodic`, also nachdem
/// sich im Tick alle bewegt haben: Wer in Tick `t` geht, war in `t` nicht mehr da.
///
/// Sein Ort ändert sich nur in gerechneten Ticks. Deshalb genügt es, die Anwesenheit als
/// Spanne zu führen und dem Ereignissprung Beginn und Ende zu nennen ([`next_due`]).
pub(crate) fn job_tick(world: &mut World) {
    let Some((id, entity)) = holder(world) else {
        return;
    };
    let now = world.resource::<Clock>().now;
    let running = post(world, entity).and_then(|p| p.shift);
    if running.is_some_and(|s| now >= s.end) {
        close(world, id, entity);
        return;
    }
    if running.is_none() {
        open(world, entity, now);
    }
    let there = is_there(world, entity);
    let Some(mut job) = world.get_mut::<Employment>(entity) else {
        return;
    };
    let shift = job.post.as_ref().and_then(|p| p.shift);
    let Some(mut shift) = shift.filter(|s| s.since.is_some() != there) else {
        return;
    };
    match shift.since.take() {
        Some(since) => shift.worked += now.ticks() - since.ticks(),
        None => shift.since = Some(now),
    }
    if let Some(post) = job.post.as_mut() {
        post.shift = Some(shift);
    }
}

/// Der lebende Spieler, wenn er eine Stelle hat.
fn holder(world: &World) -> Option<(AgentId, Entity)> {
    let id = world.get_resource::<Player>()?.id;
    let &entity = world.resource::<AgentIndex>().0.get(&id)?;
    has_post(world, entity).then_some((id, entity))
}

/// Beginnt in `now` seine Schicht, wird sie ab jetzt gezählt.
fn open(world: &mut World, entity: Entity, now: SimTime) {
    let day = now.day();
    let planned = agent_role(world, entity).and_then(|(_, role)| shift_of(role, day));
    let begins = |start: SimTime| start == now;
    if planned.is_some_and(|(start, _)| begins(start)) && on_sick_leave(world, entity, day) {
        answer(world, entity, PlayerEventKind::ShiftSick);
    }
    let Some((start, end)) = shift_on(world, entity, day).filter(|&(start, _)| begins(start))
    else {
        return;
    };
    let shift = Shift {
        start,
        end,
        since: None,
        worked: 0,
        served: 0,
        quality: 0,
    };
    if let Some(mut job) = world.get_mut::<Employment>(entity)
        && let Some(post) = job.post.as_mut()
    {
        post.shift = Some(shift);
    }
    let here = is_there(world, entity);
    answer(
        world,
        entity,
        PlayerEventKind::ShiftStarted { ends_at: end, here },
    );
}

/// Schichtende: Lohn, und wer zu wenig da war, bekommt eine Verwarnung oder die Kündigung.
/// Aus dem geschlossenen Laden geht er ([`shift_over`]).
fn close(world: &mut World, id: AgentId, entity: Entity) {
    let now = world.resource::<Clock>().now;
    let end = post(world, entity)
        .and_then(|p| p.shift)
        .map_or(now, |s| s.end);
    let Some((shift, pay, bonus)) = settle(world, entity, end) else {
        return;
    };
    let worked = shift.worked;
    let ended = PlayerEventKind::ShiftEnded { worked, pay, bonus };
    answer(world, entity, ended);
    if let Some(business) = post(world, entity).map(|p| p.business.clone()) {
        shift_over(world, &business, id, entity);
    }
    let offered = post(world, entity).is_some_and(|p| opening_of(world, &p.business).is_some());
    // Der Betrieb hat die Stelle vielleicht nicht mehr, etwa nach neuem Content.
    if !offered || absence(world, entity, shift, end) {
        dismiss(world, id, entity);
    }
}

/// War er von der abgerechneten Schicht bis `until` zu wenig da, ist das eine Fehlschicht:
/// Verwarnung, und mit der letzten eine Sperrfrist. `true`: Der Betrieb kündigt ihm.
fn absence(world: &mut World, entity: Entity, shift: Shift, until: SimTime) -> bool {
    let Some(business) = post(world, entity).map(|p| p.business.clone()) else {
        return false;
    };
    let Some(opening) = opening_of(world, &business).cloned() else {
        return false;
    };
    let passed = until.ticks() - shift.start.ticks();
    let enough = shift.worked * 100 >= passed * u64::from(opening.min_presence_percent);
    if enough || on_sick_leave(world, entity, shift.start.day()) {
        return false;
    }
    let now = world.resource::<Clock>().now;
    let Some(mut job) = world.get_mut::<Employment>(entity) else {
        return false;
    };
    let record = job.records.entry(business.clone()).or_default();
    record.warnings += 1;
    let lost = record.warnings >= opening.warnings;
    let kind = if !lost {
        MessageKind::Warning {
            business,
            count: record.warnings,
            limit: opening.warnings,
        }
    } else {
        // Ganze Tage: Zur Uhrzeit der Kündigung schließt der Laden schon.
        let rehire_at = SimTime::at(now.day() + u64::from(opening.rehire_days), 0, 0);
        record.warnings = 0;
        record.rehire_at = Some(rehire_at);
        MessageKind::Dismissal {
            business,
            rehire_at,
        }
    };
    mailbox::deliver(world, now, kind);
    lost
}

pub(crate) fn answer(world: &mut World, entity: Entity, kind: PlayerEventKind) {
    if by_hand(world, entity) {
        reply(world, kind);
    }
}

/// Wie [`answer`], auch im Autopilot: auf Eingaben, die er von überall schickt und die den
/// Autopilot nicht ausschalten.
pub(super) fn reply(world: &mut World, kind: PlayerEventKind) {
    let at = world.resource::<Clock>().now;
    world.resource_mut::<PlayerEvents>().push(PlayerEvent {
        at,
        object: NO_OBJECT,
        interaction: String::new(),
        kind,
    });
}

/// Frühester Tick ab `now`, den der Ereignissprung für seine Schicht rechnen muss.
pub(crate) fn next_due(world: &World, now: SimTime) -> Option<SimTime> {
    let (_, entity) = holder(world)?;
    let post = post(world, entity)?;
    if let Some(shift) = post.shift {
        return Some(shift.end.max(now));
    }
    let (_, role) = agent_role(world, entity)?;
    let first = post.first_day.max(now.day());
    first_shift(role, first)
        .filter(|&start| start >= now)
        .or_else(|| first_shift(role, first + 1))
}

/// Offener Lohn, je Betrieb. Den Zahltag macht `economy::weekly_payments`.
pub(crate) fn owed(world: &World, entity: Entity) -> Vec<(AccountId, Money)> {
    let records = world.get::<Employment>(entity).map(|job| &job.records);
    let open = records.into_iter().flatten();
    open.filter(|(_, r)| r.owed.is_positive())
        .map(|(business, r)| (business.clone(), r.owed))
        .collect()
}

/// `amount` ist überwiesen.
pub(crate) fn paid(world: &mut World, id: AgentId, business: AccountId, amount: Money) {
    let now = world.resource::<Clock>().now;
    let Some(&entity) = world.resource::<AgentIndex>().0.get(&id) else {
        return;
    };
    let Some(mut job) = world.get_mut::<Employment>(entity) else {
        return;
    };
    if let Some(record) = job.records.get_mut(&business) {
        record.owed -= amount;
        mailbox::deliver(world, now, MessageKind::Wage { business, amount });
    }
}

/// Was die Ansicht über seine Stelle liest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobView {
    /// Die laufende Schicht oder die nächste.
    pub start: SimTime,
    pub end: SimTime,
    pub warnings: u8,
    /// Verdient, aber noch nicht überwiesen.
    pub owed: Money,
    /// Ticks, die er in der laufenden Schicht schon im Betrieb war; `None` außerhalb.
    pub worked: Option<u64>,
}

impl SimWorld {
    /// Seine Stelle; `None`, wenn er keine hat.
    pub fn player_job(&self) -> Option<JobView> {
        let world = self.world();
        let (_, entity) = holder(world)?;
        let post = post(world, entity)?;
        let (start, end) = match post.shift {
            Some(shift) => (shift.start, shift.end),
            None => {
                let now = self.now();
                let mut days = now.day()..now.day() + 14;
                days.find_map(|day| {
                    shift_on(world, entity, day).filter(|&(start, _)| start >= now)
                })?
            }
        };
        let record = world.get::<Employment>(entity)?.records.get(&post.business);
        let record = record.copied().unwrap_or_default();
        let worked = post.shift.map(|s| {
            let since = s.since.map_or(0, |at| self.now().ticks() - at.ticks());
            s.worked + since
        });
        Some(JobView {
            start,
            end,
            warnings: record.warnings,
            owed: record.owed,
            worked,
        })
    }
}

#[cfg(test)]
mod tests;
