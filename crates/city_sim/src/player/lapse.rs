//! Zeitraffer des Spielers: wann er von selbst endet (Notiz 0059).
//!
//! `Intent::SetLapse` beginnt ihn, das Tempo setzt weiter `Intent::SetTimeScale`. Am Ende
//! jedes gerechneten Ticks prüft [`watch`], ob etwas den Spieler betrifft. Dann endet er,
//! und [`SimWorld::run_until_halt`] hält genau dort; das Frontend sendet für diesen Tick
//! 1×. [`SimWorld::run_until`] rechnet darüber hinweg, der Zustand ist derselbe.
//!
//! Geprüft wird im Tick `t` der Stand bei `t + 1`, den man nach dem Halt sieht. Der
//! Ereignissprung ([`next_due`]) rechnet deshalb für ein Ziel `z` den Tick `z − 1`.
//!
//! Im Autopilot versorgt sich der Spieler selbst: Ende einer Tätigkeit und Bedürfnisse
//! halten dann nicht, und einen Wecker stellt er auch nicht. Post, Defekt, Ziel und Schicht
//! halten weiter.
//!
//! Ohne Zeitraffer passiert hier nichts, und kein Hash ändert sich.

use super::mailbox::{Mailbox, MessageKind};
use super::till::began_serving;
use super::{Player, by_hand, place_of};
use crate::ai::NeedCurves;
use crate::components::Needs;
use crate::day_plan::DayPlans;
use crate::determinism::StateHasher;
use crate::execution::{CurrentTask, reschedule_interaction_end};
use crate::joint::Joints;
use crate::needs::{NeedGains, NeedRates, agent_rates, need_value_at};
use crate::objects::{
    ActiveInteraction, InteractionSchedule, ObjectCatalog, active_gains, wake_time_before_work,
};
use crate::scheduler::AgentIndex;
use crate::world::{Clock, SimWorld};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use city_content::{Interaction, Registry};
use city_core::{AgentId, Intent, SimTime, TimeScale};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeSet;

/// So weit liegt ein vorgeschlagener Wecker mindestens entfernt: 30 Spielminuten.
pub const SHORTEST_LAPSE: u64 = 30 * SimTime::TICKS_PER_MINUTE;

/// Der laufende Zeitraffer des Spielers. Zustand, im Hash nur, solange einer läuft.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Lapse(pub Option<ActiveLapse>);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActiveLapse {
    /// Tick des Beginns.
    pub since: SimTime,
    /// Ziel oder Wecker; `None`: bis etwas geschieht.
    pub until: Option<SimTime>,
    /// Erste noch nicht geprüfte Nachricht im Postfach.
    pub(crate) next_message: u64,
    /// Beim Beginn schon kritische Bedürfnisse. Sie beenden ihn nicht.
    pub(crate) critical: BTreeSet<String>,
    /// Beginn des Tasks, den der Spieler am Ende des letzten Ticks von Hand hatte.
    pub(crate) task: Option<SimTime>,
    /// Beginn der Schicht, von der er beim Beginn schon wusste.
    #[serde(default)]
    pub(crate) shift: Option<SimTime>,
}

impl ActiveLapse {
    pub(crate) fn hash_into(&self, h: &mut StateHasher) {
        let time = |h: &mut StateHasher, at: Option<SimTime>| match at {
            Some(at) => {
                h.write_u64(1);
                h.write_u64(at.ticks());
            }
            None => h.write_u64(0),
        };
        h.write_str("lapse");
        h.write_u64(self.since.ticks());
        time(h, self.until);
        h.write_u64(self.next_message);
        h.write_u64(self.critical.len() as u64);
        for need in &self.critical {
            h.write_str(need);
        }
        time(h, self.task);
        if self.shift.is_some() {
            time(h, self.shift);
        }
    }
}

/// Der letzte Halt, bis zum nächsten Beginn. Nur für Anzeige und Takt, weder im Hash
/// noch im Speicherstand.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct LastHalt(pub Option<Halt>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Halt {
    /// Spielzeit nach dem Tick, in dem es geschah.
    pub at: SimTime,
    pub reason: HaltReason,
}

/// Warum der Zeitraffer endete. Kommt mehreres zusammen, gilt das erste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HaltReason {
    /// Mahnung, Verwarnung, Kündigung oder Räumung im Postfach.
    Message { id: u64 },
    /// In seiner Wohnung ist etwas kaputtgegangen; `id` der Nachricht dazu.
    Defect { id: u64 },
    /// Ziel oder Wecker.
    Time,
    /// Bald beginnt seine Schicht, oder jetzt.
    Shift { start: SimTime },
    /// Was er tat, ist fertig oder abgebrochen.
    InteractionEnded,
    /// Ein Bedürfnis ist kritisch geworden.
    Need { need: String },
    /// An seiner Kasse wartet jemand, den er selbst bedient.
    Customer,
}

/// Werte aus `balance.ron`, nicht im Hash.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct LapseRules {
    /// Dringlichkeit, ab der ein Bedürfnis kritisch ist.
    pub critical_urgency: f32,
    /// Vorgeschlagene Weckzeit in Ticks nach Mitternacht.
    pub wake: u64,
    /// Vorlauf vor einer Schicht in Ticks.
    pub shift_lead: u64,
}

impl LapseRules {
    pub fn from_registry(registry: &Registry) -> Self {
        let player = &registry.balance.player;
        let ticks = |minutes: u32| u64::from(minutes) * SimTime::TICKS_PER_MINUTE;
        Self {
            critical_urgency: player.critical_urgency_milli as f32 / 1000.0,
            wake: ticks(player.wake_minute),
            shift_lead: ticks(player.shift_lead_minutes),
        }
    }
}

/// Warum [`SimWorld::run_until_halt`] endete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Stop {
    /// Am Ziel, ohne Halt.
    Reached,
    /// Der Zeitraffer endete eben, der Grund steht in [`SimWorld::last_halt`].
    Halt,
}

/// Was `intents::apply_intents` für den Zeitraffer braucht.
#[derive(SystemParam)]
pub struct LapseInput<'w> {
    lapse: ResMut<'w, Lapse>,
    last: ResMut<'w, LastHalt>,
    player: Option<Res<'w, Player>>,
    agents: Res<'w, AgentIndex>,
}

impl LapseInput<'_> {
    /// Beginn und Ende aus `intent`. 1× beendet ihn auch; ohne lebenden Spieler beginnt
    /// keiner.
    pub fn apply(&mut self, intent: &Intent, now: SimTime, mailbox: &Mailbox) {
        match intent {
            Intent::SetLapse(Some(goal)) => {
                let lives = |p: &Res<Player>| self.agents.0.contains_key(&p.id);
                if self.player.as_ref().is_some_and(lives) {
                    self.last.0 = None;
                    // Bedürfnisse und Task trägt `watch` in diesem Tick ein.
                    self.lapse.0 = Some(ActiveLapse {
                        since: now,
                        until: goal.until,
                        next_message: mailbox.next_id,
                        critical: BTreeSet::new(),
                        task: None,
                        shift: None,
                    });
                }
            }
            Intent::SetLapse(None) | Intent::SetTimeScale(TimeScale::X1) => self.lapse.0 = None,
            _ => {}
        }
    }
}

fn living_player(world: &World) -> Option<(AgentId, Entity)> {
    let id = world.get_resource::<Player>()?.id;
    let entity = world.resource::<AgentIndex>().0.get(&id)?;
    Some((id, *entity))
}

/// Verlauf der Bedürfnisse, solange sich nichts ereignet.
struct Course<'w> {
    needs: &'w Needs,
    rates: Cow<'w, NeedRates>,
    gains: NeedGains,
}

impl<'w> Course<'w> {
    fn of(world: &'w World, player: Entity) -> Option<Self> {
        let active = world.get::<ActiveInteraction>(player);
        Some(Self {
            needs: world.get::<Needs>(player)?,
            rates: agent_rates(world, player),
            gains: active_gains(world.resource::<ObjectCatalog>(), active),
        })
    }

    /// Kritische Bedürfnisse bei `at`, nach ID.
    fn critical(&self, world: &World, at: SimTime) -> impl Iterator<Item = &'w String> {
        self.needs.values.keys().filter(move |need| {
            let value = need_value_at(self.needs, need, at, &self.rates, &self.gains);
            value.is_some_and(|value| is_critical(world, need, value))
        })
    }

    /// Das erste, das beim Beginn noch nicht kritisch war.
    fn newly_critical(&self, world: &World, lapse: &ActiveLapse, at: SimTime) -> Option<String> {
        let mut critical = self.critical(world, at);
        critical.find(|n| !lapse.critical.contains(*n)).cloned()
    }
}

fn is_critical(world: &World, need: &str, value: f32) -> bool {
    let def = world.resource::<NeedCurves>().0.get(need);
    let from = world.resource::<LapseRules>().critical_urgency;
    def.is_some_and(|def| def.urgency_at(value) >= from)
}

/// Beginn seines Tasks, von Hand. Im Autopilot `None`: Wer ihn ausschaltet, hat damit noch
/// nichts beendet.
fn task_start(world: &World, player: Entity) -> Option<SimTime> {
    if !by_hand(world, player) {
        return None;
    }
    world.get::<CurrentTask>(player).map(|t| t.started_at)
}

/// Nächste Schicht nach `now` und wann der Zeitraffer dafür endet: mit dem Vorlauf aus dem
/// Content, bei weitem Weg wie der Wecker der Bewohner.
///
/// `None` ohne Stelle: Nur mit ihr hat er einen Tagesplan mit Schichten (Notiz 0063).
fn shift_point(world: &World, player: Entity, now: SimTime) -> Option<(SimTime, SimTime)> {
    let start = world.get::<DayPlans>(player)?.next_shift_start(now)?;
    let lead = world.resource::<LapseRules>().shift_lead;
    let point = SimTime(start.ticks().saturating_sub(lead));
    let leave = place_of(world, player)
        .and_then(|from| wake_time_before_work(world, player, from, now))
        .unwrap_or(point);
    Some((start, point.min(leave)))
}

/// Wann der Zeitraffer für die Schicht ab `start` endet. Wer erst im Vorlauf beginnt, weiß
/// von ihr, und er endet mit ihrem Beginn; auch wenn der Vorlauf unterwegs kürzer wird.
fn shift_halt(lapse: &ActiveLapse, start: SimTime, point: SimTime) -> SimTime {
    if lapse.shift == Some(start) {
        start
    } else {
        point
    }
}

/// Neue Nachricht, die den Zeitraffer beendet; Dringendes vor einem Defekt.
fn new_message(world: &World, lapse: &ActiveLapse) -> Option<HaltReason> {
    let messages = &world.resource::<Mailbox>().messages;
    let new = messages.iter().filter(|m| m.id >= lapse.next_message);
    let mut defect = None;
    for &super::Message { id, ref kind, .. } in new {
        match kind {
            MessageKind::Reminder { .. }
            | MessageKind::SecondReminder { .. }
            | MessageKind::Termination { .. }
            | MessageKind::Eviction { .. }
            | MessageKind::Stored { .. }
            | MessageKind::Warning { .. }
            | MessageKind::Dismissal { .. }
            | MessageKind::HouseOffer { .. }
            | MessageKind::HouseRateOpen { .. }
            | MessageKind::HouseLost { .. }
            | MessageKind::Applications { .. }
            | MessageKind::TenantCancelled { .. }
            // Hier kann er noch etwas tun: reparieren oder neu inserieren (Notiz 0100).
            | MessageKind::TenantUnhappy { .. }
            | MessageKind::TenantMovedOut { .. }
            | MessageKind::BillOverdue { .. } => return Some(HaltReason::Message { id }),
            MessageKind::Defect { .. } | MessageKind::HouseDefect { .. } => {
                defect.get_or_insert(HaltReason::Defect { id });
            }
            MessageKind::SocialBenefit { .. }
            | MessageKind::BenefitCut { .. }
            | MessageKind::HouseTaxOpen { .. }
            | MessageKind::Rent { .. }
            | MessageKind::Repair { .. }
            | MessageKind::Hired { .. }
            | MessageKind::Wage { .. }
            | MessageKind::GigCrates { .. }
            | MessageKind::GigRepair { .. }
            | MessageKind::GigShift { .. }
            | MessageKind::MovedIn { .. }
            | MessageKind::Reinstated { .. }
            | MessageKind::HouseBought { .. }
            | MessageKind::HousePaidOff { .. }
            | MessageKind::HouseRepaired { .. }
            | MessageKind::TenantMovedIn { .. }
            | MessageKind::RentReduced { .. }
            | MessageKind::RepairBill { .. }
            | MessageKind::TenantLeaves { .. } => {}
        }
    }
    defect
}

/// Was den Zeitraffer im Tick `now` beendet, in der Rangfolge von [`HaltReason`].
fn halt_reason(world: &World, lapse: &ActiveLapse, now: SimTime) -> Option<HaltReason> {
    let after = now + 1;
    if let Some(reason) = new_message(world, lapse) {
        return Some(reason);
    }
    let (_, player) = living_player(world)?;
    if lapse.until.is_some_and(|until| after >= until) {
        return Some(HaltReason::Time);
    }
    if let Some((start, point)) = shift_point(world, player, now)
        && after >= shift_halt(lapse, start, point)
    {
        return Some(HaltReason::Shift { start });
    }
    if !by_hand(world, player) {
        return None;
    }
    if lapse.task.is_some() && task_start(world, player) != lapse.task {
        return Some(HaltReason::InteractionEnded);
    }
    if began_serving(world, player, now) {
        return Some(HaltReason::Customer);
    }
    let need = Course::of(world, player)?.newly_critical(world, lapse, after)?;
    Some(HaltReason::Need { need })
}

/// Letztes System jedes Ticks: beendet den Zeitraffer, wenn etwas den Spieler betrifft.
pub(crate) fn watch(world: &mut World) {
    if world.resource::<Lapse>().0.is_none() {
        return;
    }
    let now = world.resource::<Clock>().now;
    let player = living_player(world);
    let mut lapse = world.resource_mut::<Lapse>().0.take().expect("läuft");
    if lapse.since == now
        && let Some((id, player)) = player
    {
        if let Some(until) = lapse.until {
            set_alarm(world, id, player, until);
        }
        let course = Course::of(world, player);
        lapse.critical = course
            .map(|c| c.critical(world, now + 1).cloned().collect())
            .unwrap_or_default();
        lapse.task = task_start(world, player);
        lapse.shift = shift_point(world, player, now)
            .filter(|&(_, point)| point <= now)
            .map(|(start, _)| start);
    }
    if let Some(reason) = halt_reason(world, &lapse, now) {
        let at = now + 1;
        world.resource_mut::<LastHalt>().0 = Some(Halt { at, reason });
        return;
    }
    // Ohne Spieler endet er still.
    let Some((_, player)) = player else {
        return;
    };
    lapse.next_message = world.resource::<Mailbox>().next_id;
    // Wer erst jetzt etwas beginnt, wartet bis zu dessen Ende.
    lapse.task = task_start(world, player);
    world.resource_mut::<Lapse>().0 = Some(lapse);
}

/// Wer schläft, schläft bis `until`, höchstens so lange, wie die Interaktion es erlaubt:
/// Der Wecker ersetzt das gezogene Ende, früher wie später.
fn set_alarm(world: &mut World, id: AgentId, player: Entity, until: SimTime) {
    // Ein gemeinsames Ende ändert er nicht allein; heute schläft man auch nur allein.
    if !by_hand(world, player) || world.resource::<Joints>().contains(id) {
        return;
    }
    let active = world.get::<ActiveInteraction>(player);
    let latest = active
        .and_then(|a| Some(a.started_at + sleep(world, &a.interaction_id)?.duration.max_ticks()));
    let Some(latest) = latest else {
        return;
    };
    let now = world.resource::<Clock>().now;
    let ends_at = until.min(latest).max(now + 1);
    if let Some(mut active) = world.get_mut::<ActiveInteraction>(player) {
        active.ends_at = ends_at;
    }
    world
        .resource_mut::<InteractionSchedule>()
        .record(id, ends_at);
    reschedule_interaction_end(world, id, player, ends_at);
}

/// Die Interaktion `id`, wenn sie einen Wecker hat.
fn sleep<'w>(world: &'w World, id: &str) -> Option<&'w Interaction> {
    let interactions = &world.resource::<ObjectCatalog>().interactions;
    interactions.get(id).filter(|i| i.ends_before_work)
}

/// Frühester Tick ab `now`, den der Ereignissprung für den Zeitraffer rechnen muss,
/// höchstens `bound`, der früheste andere Termin.
///
/// Bis dahin ändert sich nur die Zeit: Jedes Bedürfnis läuft gleichmäßig in eine Richtung,
/// und die Dringlichkeit fällt mit seinem Wert. Es genügt also, beide Enden zu prüfen und
/// dazwischen zu halbieren.
pub(crate) fn next_due(world: &World, now: SimTime, bound: SimTime) -> SimTime {
    let Some(lapse) = &world.resource::<Lapse>().0 else {
        return bound;
    };
    let Some((_, player)) = living_player(world) else {
        return now;
    };
    // Auch, was zwischen zwei Ticks von außen kam.
    let unseen = world.resource::<Mailbox>().next_id > lapse.next_message;
    if unseen || halt_reason(world, lapse, now).is_some() {
        return now;
    }
    let shift = shift_point(world, player, now);
    let shift = shift.map(|(start, point)| shift_halt(lapse, start, point));
    let bound = [lapse.until, shift]
        .into_iter()
        .flatten()
        .map(|at| SimTime(at.ticks() - 1))
        .fold(bound, SimTime::min)
        .max(now);
    let course = by_hand(world, player).then(|| Course::of(world, player));
    let Some(course) = course.flatten() else {
        return bound;
    };
    let halts = |tick: SimTime| course.newly_critical(world, lapse, tick + 1).is_some();
    if !halts(bound) {
        return bound;
    }
    // `clear` hält nicht, `due` schon.
    let (mut clear, mut due) = (now.ticks(), bound.ticks());
    while clear + 1 < due {
        let middle = clear + (due - clear) / 2;
        if halts(SimTime(middle)) {
            due = middle;
        } else {
            clear = middle;
        }
    }
    SimTime(due)
}

impl SimWorld {
    /// Wie [`SimWorld::run_until`], endet aber nach dem Tick, in dem der Zeitraffer des
    /// Spielers von selbst endet.
    pub fn run_until_halt(&mut self, target: SimTime, fast_path: bool) -> Stop {
        while self.now() < target {
            let stepped = self.advance(target, fast_path);
            if stepped && self.last_halt().is_some_and(|h| h.at == self.now()) {
                return Stop::Halt;
            }
        }
        Stop::Reached
    }

    /// Der laufende Zeitraffer des Spielers.
    pub fn lapse(&self) -> Option<&ActiveLapse> {
        self.world().resource::<Lapse>().0.as_ref()
    }

    /// Wann und warum der letzte Zeitraffer von selbst endete. Bleibt bis zum nächsten
    /// Beginn; nach dem Laden `None`.
    pub fn last_halt(&self) -> Option<&Halt> {
        self.world().resource::<LastHalt>().0.as_ref()
    }

    /// Höchstes Tempo für den Spieler: im Schlaf 120×, sonst 20×. Ohne Spieler unbegrenzt.
    /// Die Simulation nennt es nur, `Intent::SetTimeScale` begrenzt sie nie.
    pub fn max_scale(&self) -> TimeScale {
        let world = self.world();
        let Some((_, player)) = living_player(world) else {
            return TimeScale::Headless;
        };
        match world.get::<ActiveInteraction>(player) {
            Some(active) if sleep(world, &active.interaction_id).is_some() => TimeScale::X120,
            _ => TimeScale::X20,
        }
    }

    /// Späteste Weckzeit für `interaction`: ihre Höchstdauer ab jetzt oder, wenn der Spieler
    /// sie schon ausführt, ab ihrem Beginn. `None` ohne Spieler oder ohne Wecker.
    pub fn latest_alarm(&self, interaction: &str) -> Option<SimTime> {
        let world = self.world();
        let (_, player) = living_player(world)?;
        let longest = sleep(world, interaction)?.duration.max_ticks();
        let active = world.get::<ActiveInteraction>(player);
        let running = active.filter(|a| a.interaction_id == interaction);
        Some(running.map_or(self.now(), |a| a.started_at) + longest)
    }

    /// Vorgeschlagene Weckzeit für `interaction`: rechtzeitig vor der nächsten Schicht,
    /// sonst zur Weckzeit aus dem Content, frühestens in [`SHORTEST_LAPSE`] und nie nach
    /// [`SimWorld::latest_alarm`].
    pub fn suggested_alarm(&self, interaction: &str) -> Option<SimTime> {
        let world = self.world();
        let latest = self.latest_alarm(interaction)?;
        let (_, player) = living_player(world)?;
        let earliest = self.now() + SHORTEST_LAPSE;
        let wake = match shift_point(world, player, self.now()) {
            Some((_, point)) => point.max(earliest),
            None => {
                let midnight = SimTime(earliest.day() * SimTime::TICKS_PER_DAY);
                let today = midnight + world.resource::<LapseRules>().wake;
                if today >= earliest {
                    today
                } else {
                    today + SimTime::TICKS_PER_DAY
                }
            }
        };
        Some(wake.min(latest))
    }

    /// Ist das Bedürfnis `need` des Spielers beim Wert `value` kritisch? Dieselbe Grenze
    /// beendet den Zeitraffer.
    pub fn need_is_critical(&self, need: &str, value: f32) -> bool {
        is_critical(self.world(), need, value)
    }
}

#[cfg(test)]
mod tests;
