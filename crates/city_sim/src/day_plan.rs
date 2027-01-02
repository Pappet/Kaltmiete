//! Rollen und tägliche Tagespläne – Ebene 1 des NPC-Modells
//! (Umsetzungsplan M1, Aufgabe 1.5; Projektplan „Rollen“, „Ebene 1: Tagesplan“).
//!
//! Tagespläne werden täglich ab 04:00 für den **folgenden** Tag erzeugt
//! (Projektplan, „Ebene 1: Tagesplan“), deterministisch über
//! `DAY_PLAN_SPREAD_TICKS` aufeinanderfolgende Ticks verteilt (nach `AgentId`),
//! damit bei vielen Agenten keine Tick-Spitze entsteht. Jeder Agent hält in
//! [`DayPlans`] den Plan für heute und – ab seinem Erzeugungs-Slot – für morgen,
//! hat also auch zwischen 00:00 und 04:00 einen gültigen Planblock.

use crate::components::Agent;
use crate::determinism::{StateHasher, agent_rng, splitmix64};
use crate::player::autopilot::{AUTOPILOT_ROLE, Autopilot};
use crate::world::{Clock, WorldSeed};
use bevy_ecs::prelude::*;
use city_content::{Registry, RoleDef, ShiftDef};
use city_core::{AgentId, PlaceId, SimTime, Weekday};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::Rng;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

/// Stunde des Tages, ab der die Tagespläne erzeugt werden (04:00).
pub const DAY_PLAN_HOUR: u64 = 4;

/// Tick innerhalb des Spieltags für 04:00 (4 × 7200 = 28 800).
pub const DAY_PLAN_START_TICK_OF_DAY: u64 = DAY_PLAN_HOUR * SimTime::TICKS_PER_HOUR;

/// Anzahl der Ticks ab 04:00, über die die Planerzeugung der Agenten verteilt wird
/// (16 Ticks = 8 Spielsekunden).
pub const DAY_PLAN_SPREAD_TICKS: u64 = 16;

/// Tag der Schlaf-Interaktionen; in Schlaf- und Nachtblöcken ihre
/// Hauptaufgabe (Notiz 0014).
pub const SLEEP_TAG: &str = "sleep";
/// Tag der Körperpflege am Morgen (z. B. Duschen); in der Morgenroutine ihre
/// Hauptaufgabe (Notiz 0022).
pub const MORNING_TAG: &str = "morning";

/// Erlaubte Tags eines Krank-Blocks: schlafen, ausruhen, fernsehen, kochen und
/// Mitgebrachtes essen. Ohne `shop` gibt es in dieser Zeit keine
/// Haushaltsaufgabe; ohne `eat`, `drink` und `social` kosten Kiosk, Bäckerei
/// und Treffen die weiche Planabweichung. Ein Anreiz, kein Verbot.
pub const SICK_TAGS: [&str; 9] = [
    SLEEP_TAG, "rest", "bladder", "hygiene", "thirst", "cook", "leisure", "fun", "food.eat",
];

/// Erlaubte Tags der Freizeit am Tag.
const LEISURE_TAGS: [&str; 7] = ["leisure", "fun", "rest", "social", "shop", "eat", "drink"];

/// Maximale zufällige Abweichung der Weckzeit an freien Tagen (±Minuten).
pub const OFF_DAY_WAKE_JITTER_MINUTES: u16 = 15;
/// Maximale zufällige Abweichung des Abendessens (±Minuten).
pub const DINNER_JITTER_MINUTES: u16 = 15;
/// Maximale zufällige Abweichung des Nachtbeginns (±Minuten).
pub const NIGHT_JITTER_MINUTES: u16 = 20;

/// Fehler beim Zuweisen einer Rolle.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum RoleError {
    #[error("unbekannte Rollen-ID `{0}`")]
    UnknownRole(String),
}

/// Katalog aller geladenen Rollen aus der `Registry`.
#[derive(Resource, Clone, Debug, Default)]
pub struct RoleCatalog {
    pub roles: BTreeMap<String, RoleDef>,
}

impl RoleCatalog {
    pub fn from_registry(registry: &Registry) -> Self {
        Self {
            roles: registry.roles.clone(),
        }
    }
}

/// Zählt Agenten mit Rolle, damit `SimWorld::next_event_tick` das 04:00-Fenster
/// nur berücksichtigt, wenn tatsächlich Rollen-Agenten vorhanden sind.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct DayPlanTracker {
    pub role_agents: usize,
}

/// Zugewiesene Rolle und optionaler Arbeitsort eines Agenten.
#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Role {
    pub role_id: String,
    pub workplace: Option<PlaceId>,
}

/// Art eines Tagesplan-Blocks (Projektplan, „Ebene 1: Tagesplan“).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlockKind {
    Sleep,
    MorningRoutine,
    Work,
    Leisure,
    Dinner,
    Night,
    /// Ausgefallene Schicht: Der Bewohner ist krankgemeldet ([`crate::status`]).
    Sick,
}

impl BlockKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            BlockKind::Sleep => "Schlaf",
            BlockKind::MorningRoutine => "Morgen",
            BlockKind::Work => "Arbeit",
            BlockKind::Leisure => "Freizeit",
            BlockKind::Dinner => "Abendessen",
            BlockKind::Night => "Nacht",
            BlockKind::Sick => "Krank",
        }
    }

    /// Schlafenszeit: Schlaf- und Nachtblock (Notiz 0014).
    pub const fn is_bedtime(self) -> bool {
        matches!(self, BlockKind::Sleep | BlockKind::Night)
    }

    pub const fn discriminant(self) -> u64 {
        match self {
            BlockKind::Sleep => 0,
            BlockKind::MorningRoutine => 1,
            BlockKind::Work => 2,
            BlockKind::Leisure => 3,
            BlockKind::Dinner => 4,
            BlockKind::Night => 5,
            BlockKind::Sick => 6,
        }
    }
}

/// Verbindlichkeit eines Planblocks für die Utility-AI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlockHardness {
    /// Pflichtblock (z. B. Arbeit, Schlaf): hohe Planabweichungsstrafe.
    Hard,
    /// Weicher Rahmen (z. B. Morgenroutine, Abendessen).
    Soft,
    /// Offener Block (Freizeit): freie Wahl nach Bedürfnissen und Vorlieben.
    Open,
}

impl BlockHardness {
    pub const fn as_str(self) -> &'static str {
        match self {
            BlockHardness::Hard => "hart",
            BlockHardness::Soft => "weich",
            BlockHardness::Open => "offen",
        }
    }

    pub const fn discriminant(self) -> u64 {
        match self {
            BlockHardness::Hard => 0,
            BlockHardness::Soft => 1,
            BlockHardness::Open => 2,
        }
    }
}

/// Einzelner Zeitblock im Tagesplan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanBlock {
    pub kind: BlockKind,
    pub hardness: BlockHardness,
    /// Beginn in Spielminuten seit Mitternacht (0..1440).
    pub start_minute: u16,
    /// Ende in Spielminuten seit Mitternacht (1..=1440).
    pub end_minute: u16,
    /// Erlaubte Task-/Interaktions-Tags in diesem Block.
    pub allowed_tags: Vec<String>,
}

/// Spätestes Ende eines Arbeitsblocks (Minute des Tages), wie es
/// [`generate_day_plan`] erzeugt; auch das Halten geht nicht darüber hinaus.
pub const MAX_WORK_END_MINUTE: u16 = 1410;

/// Tagesplan eines Agenten für genau einen Spieltag.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayPlan {
    /// Spieltag, für den dieser Plan gilt (`None`, bevor der erste Plan erzeugt wurde).
    pub day: Option<u64>,
    pub weekday: Option<Weekday>,
    /// Lückenlose, zeitlich sortierte Planblöcke für `0..1440` Minuten.
    pub blocks: Vec<PlanBlock>,
}

impl DayPlan {
    /// Liefert den aktiven Planblock zur Uhrzeit `time`, sofern der Plan für
    /// genau diesen Spieltag gilt (`self.day == Some(time.day())`), sonst `None`.
    /// Für die Abfrage über Tagesgrenzen hinweg [`DayPlans::block_at`] verwenden.
    pub fn block_at(&self, time: SimTime) -> Option<&PlanBlock> {
        if self.day != Some(time.day()) {
            return None;
        }
        let minute = (time.hour() * 60 + time.minute()) as u16;
        self.blocks
            .iter()
            .find(|b| minute >= b.start_minute && minute < b.end_minute)
    }

    /// Setzt das Ende des harten Arbeitsblocks, der `at_minute` enthält, auf
    /// `end_minute` (auch früher, nie vor seinen Beginn, höchstens
    /// [`MAX_WORK_END_MINUTE`] wie [`generate_day_plan`]). Der Folgeblock
    /// beginnt dort, verschluckte Folgeblöcke entfallen. Liefert das alte
    /// Ende; `None`, wenn bei `at_minute` kein harter Arbeitsblock liegt
    /// (Halten des Personals, Issue #51, Entwurf 6.3).
    pub fn set_work_end(&mut self, at_minute: u16, end_minute: u16) -> Option<u16> {
        let i = self
            .blocks
            .iter()
            .position(|b| at_minute >= b.start_minute && at_minute < b.end_minute)?;
        let block = &mut self.blocks[i];
        if block.kind != BlockKind::Work || block.hardness != BlockHardness::Hard {
            return None;
        }
        let old = block.end_minute;
        let end = end_minute
            .min(MAX_WORK_END_MINUTE.max(old))
            .max(block.start_minute + 1);
        block.end_minute = end;
        let next = i + 1;
        while self.blocks.get(next).is_some_and(|b| b.end_minute <= end) {
            self.blocks.remove(next);
        }
        if let Some(b) = self.blocks.get_mut(next) {
            b.start_minute = end;
        }
        Some(old)
    }

    /// Legt die Arbeit dieses Tages auf `start` bis `end`, für eine Vertretung mit anderen
    /// Zeiten, als der Plan gezogen hat (Notiz 0094): Der Block davor reicht bis `start`, der
    /// danach beginnt mit `end`.
    pub(crate) fn set_work_hours(&mut self, start: u16, end: u16) {
        let works = |b: &PlanBlock| b.kind == BlockKind::Work && b.hardness == BlockHardness::Hard;
        let Some(first) = self.blocks.iter().position(works) else {
            return;
        };
        // Was ganz nach dem neuen Beginn läge, entfällt.
        let kept = self.blocks[..first]
            .iter()
            .filter(|b| b.start_minute < start);
        let kept = kept.count();
        self.blocks.drain(kept..first);
        if let Some(before) = kept.checked_sub(1) {
            self.blocks[before].end_minute = start;
        }
        self.blocks[kept].start_minute = start;
        self.set_work_end(start, end);
    }

    /// Krankmeldung für diesen Tag: Jeder harte Arbeitsblock wird zu einem
    /// weichen Krank-Block mit [`SICK_TAGS`]. Die Zeiten bleiben, damit auch die
    /// Blockgrenzen, nach denen Weckzeiten geplant sind.
    pub fn call_in_sick(&mut self) {
        for block in &mut self.blocks {
            if block.kind == BlockKind::Work && block.hardness == BlockHardness::Hard {
                block.kind = BlockKind::Sick;
                block.hardness = BlockHardness::Soft;
                block.allowed_tags = vec_strings(&SICK_TAGS);
            }
        }
    }

    /// Keine Schicht an diesem Tag: Jeder harte Arbeitsblock wird Freizeit (Tag des Auszugs,
    /// Notiz 0080). Die Zeiten bleiben wie bei [`Self::call_in_sick`]. `false`, wenn es keinen gab.
    pub(crate) fn take_day_off(&mut self) -> bool {
        let mut found = false;
        for block in &mut self.blocks {
            if block.kind == BlockKind::Work && block.hardness == BlockHardness::Hard {
                block.kind = BlockKind::Leisure;
                block.hardness = BlockHardness::Open;
                block.allowed_tags = vec_strings(&LEISURE_TAGS);
                found = true;
            }
        }
        found
    }

    /// Ersetzt die Blöcke ab der Blockgrenze `from_minute` durch die von
    /// `generated` (auf `from_minute` gekürzt): Folgeblöcke, die ein Halten
    /// verkürzt oder verschluckt hat, kommen aus dem erzeugten Plan zurück
    /// (Freigabe, Entwurf 6.3).
    pub fn restore_after(&mut self, generated: &DayPlan, from_minute: u16) {
        self.blocks.retain(|b| b.end_minute <= from_minute);
        self.blocks.extend(
            generated
                .blocks
                .iter()
                .filter(|b| b.end_minute > from_minute)
                .map(|b| PlanBlock {
                    start_minute: b.start_minute.max(from_minute),
                    ..b.clone()
                }),
        );
    }

    /// Lesbare einzeilige Zusammenfassung (für Logs, Monitor und Snapshot-Tests).
    pub fn format_summary(&self) -> String {
        let header = match (self.day, self.weekday) {
            (Some(day), Some(wd)) => format!("Tag {} ({wd:?}): ", day + 1),
            _ => String::from("<leer>"),
        };
        let parts: Vec<String> = self
            .blocks
            .iter()
            .map(|b| {
                format!(
                    "{:02}:{:02}-{:02}:{:02} {}({})",
                    b.start_minute / 60,
                    b.start_minute % 60,
                    b.end_minute / 60,
                    b.end_minute % 60,
                    b.kind.as_str(),
                    b.hardness.as_str()
                )
            })
            .collect();
        format!("{header}{}", parts.join(" | "))
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        match self.day {
            Some(day) => {
                h.write_u64(1);
                h.write_u64(day);
            }
            None => h.write_u64(0),
        }
        h.write_u64(self.blocks.len() as u64);
        for b in &self.blocks {
            h.write_u64(b.kind.discriminant());
            h.write_u64(b.hardness.discriminant());
            h.write_u64(u64::from(b.start_minute));
            h.write_u64(u64::from(b.end_minute));
            h.write_u64(b.allowed_tags.len() as u64);
            for tag in &b.allowed_tags {
                h.write_str(tag);
            }
        }
    }
}

/// Die Tagespläne eines Agenten: höchstens zwei aufeinanderfolgende Spieltage
/// (heute und, sobald erzeugt, morgen).
#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayPlans {
    /// Plan des früheren der beiden Tage (in der Regel heute).
    pub current: DayPlan,
    /// Plan des späteren Tages (morgen) oder leer, solange er noch nicht erzeugt ist.
    pub next: DayPlan,
}

impl DayPlans {
    /// Pläne eines Agenten, der erst ab `now` plant: der für heute und, wenn sein
    /// 04:00-Slot heute schon vorbei ist, auch der für morgen. Sonst erzeugt ihn
    /// der Slot.
    pub(crate) fn from_now(world_seed: u64, id: AgentId, now: SimTime, role: &RoleDef) -> Self {
        let today = now.day();
        let mut plans = Self::default();
        plans.insert(generate_day_plan(world_seed, id, today, role));
        if now > day_plan_generation_tick(today, id) {
            plans.insert(generate_day_plan(world_seed, id, today + 1, role));
        }
        plans
    }

    /// Plan für Spieltag `day`, falls vorhanden.
    pub fn for_day(&self, day: u64) -> Option<&DayPlan> {
        [&self.current, &self.next]
            .into_iter()
            .find(|p| p.day == Some(day))
    }

    /// Plan für Spieltag `day` zum Ändern, falls vorhanden.
    pub fn for_day_mut(&mut self, day: u64) -> Option<&mut DayPlan> {
        [&mut self.current, &mut self.next]
            .into_iter()
            .find(|p| p.day == Some(day))
    }

    /// Aktiver Planblock zur Uhrzeit `time` aus dem Plan dieses Spieltags.
    pub fn block_at(&self, time: SimTime) -> Option<&PlanBlock> {
        self.for_day(time.day())?.block_at(time)
    }

    /// Beginn der nächsten Schicht nach `now`: frühester Start eines harten
    /// Arbeitsblocks in den vorhandenen Plänen. Ein Arbeitsblock, der direkt an
    /// einen harten Arbeitsblock anschließt (Schicht über Mitternacht), ist
    /// kein neuer Schichtbeginn. `None`, wenn die bekannten Pläne keine
    /// kommende Schicht enthalten.
    pub fn next_shift_start(&self, now: SimTime) -> Option<SimTime> {
        let minute = SimTime::TICKS_PER_MINUTE;
        let mut work: Vec<(u64, u64)> = [&self.current, &self.next]
            .into_iter()
            .filter_map(|p| p.day.map(|d| (d * SimTime::TICKS_PER_DAY, p)))
            .flat_map(|(base, plan)| {
                plan.blocks
                    .iter()
                    .filter(|b| b.kind == BlockKind::Work && b.hardness == BlockHardness::Hard)
                    .map(move |b| {
                        (
                            base + u64::from(b.start_minute) * minute,
                            base + u64::from(b.end_minute) * minute,
                        )
                    })
            })
            .collect();
        work.sort_unstable();
        work.iter()
            .enumerate()
            .filter(|&(i, &(start, _))| i == 0 || work[i - 1].1 != start)
            .map(|(_, &(start, _))| start)
            .find(|&start| start > now.ticks())
            .map(SimTime::from_ticks)
    }

    /// Planmäßige Weckzeit (Notiz 0014): Liegt `now` in einem harten Schlaf-
    /// oder Nachtblock, das Ende der zusammenhängenden Schlafenszeit, auch über
    /// Mitternacht in den Plan des nächsten Tages hinein. `None` außerhalb der
    /// Schlafenszeit.
    pub fn bedtime_end(&self, now: SimTime) -> Option<SimTime> {
        let minute = SimTime::TICKS_PER_MINUTE;
        let mut blocks: Vec<(u64, u64, bool)> = [&self.current, &self.next]
            .into_iter()
            .filter_map(|p| p.day.map(|d| (d * SimTime::TICKS_PER_DAY, p)))
            .flat_map(|(base, plan)| {
                plan.blocks.iter().map(move |b| {
                    (
                        base + u64::from(b.start_minute) * minute,
                        base + u64::from(b.end_minute) * minute,
                        b.kind.is_bedtime() && b.hardness == BlockHardness::Hard,
                    )
                })
            })
            .collect();
        blocks.sort_unstable();
        let at = blocks
            .iter()
            .position(|&(start, end, _)| start <= now.ticks() && now.ticks() < end)?;
        if !blocks[at].2 {
            return None;
        }
        let mut end = blocks[at].1;
        for &(start, next_end, bedtime) in &blocks[at + 1..] {
            if start != end || !bedtime {
                break;
            }
            end = next_end;
        }
        Some(SimTime::from_ticks(end))
    }

    /// Nimmt einen neu erzeugten Plan auf. Ein Plan für denselben Tag wird
    /// ersetzt; behalten werden die beiden spätesten Tage.
    /// Ein Plan ohne Tag (`day == None`) wird ignoriert.
    pub fn insert(&mut self, plan: DayPlan) {
        if plan.day.is_none() {
            return;
        }
        let mut plans: Vec<DayPlan> = [
            std::mem::take(&mut self.current),
            std::mem::take(&mut self.next),
        ]
        .into_iter()
        .filter(|p| p.day.is_some() && p.day != plan.day)
        .collect();
        plans.push(plan);
        plans.sort_by_key(|p| p.day);
        let skip = plans.len().saturating_sub(2);
        let mut latest = plans.into_iter().skip(skip);
        self.current = latest.next().unwrap_or_default();
        self.next = latest.next().unwrap_or_default();
    }

    pub fn hash_into(&self, h: &mut StateHasher) {
        self.current.hash_into(h);
        self.next.hash_into(h);
    }
}

/// Absoluter Tick, an dem `agent_id` an Spieltag `day` den Tagesplan für
/// `day + 1` erzeugt.
pub const fn day_plan_generation_tick(day: u64, agent_id: AgentId) -> SimTime {
    SimTime(
        day * SimTime::TICKS_PER_DAY
            + DAY_PLAN_START_TICK_OF_DAY
            + (agent_id.raw() as u64 % DAY_PLAN_SPREAD_TICKS),
    )
}

/// Frühester Tick ab `now` (einschließlich), der im 04:00-Planerzeugungsfenster liegt.
/// Grundlage dafür, dass der Ereignissprung kein Planerzeugungs-Tick überspringt.
pub const fn next_day_plan_window_tick(now: SimTime) -> SimTime {
    let day = now.day();
    let tod = now.tick_of_day();
    let window_end = DAY_PLAN_START_TICK_OF_DAY + DAY_PLAN_SPREAD_TICKS;
    if tod < DAY_PLAN_START_TICK_OF_DAY {
        SimTime(day * SimTime::TICKS_PER_DAY + DAY_PLAN_START_TICK_OF_DAY)
    } else if tod < window_end {
        now
    } else {
        SimTime((day + 1) * SimTime::TICKS_PER_DAY + DAY_PLAN_START_TICK_OF_DAY)
    }
}

/// Entstehen in diesem Tick Tagespläne?
pub(crate) const fn is_planning(now: SimTime) -> bool {
    let tod = now.tick_of_day();
    tod >= DAY_PLAN_START_TICK_OF_DAY && tod < DAY_PLAN_START_TICK_OF_DAY + DAY_PLAN_SPREAD_TICKS
}

/// Erzeugt den Tagesplan eines Agenten für `day` rein deterministisch aus
/// `world_seed`, `agent_id`, `day` und `role`.
///
/// Garantiert für alle von [`RoleDef::validate`] akzeptierten Schichten eine
/// lückenlose, streng aufsteigende Zerlegung von `0..1440` Spielminuten mit
/// unveränderter Schichtdauer.
pub fn generate_day_plan(world_seed: u64, agent_id: AgentId, day: u64, role: &RoleDef) -> DayPlan {
    let weekday = Weekday::from_day_index(day);
    let mut rng = agent_rng(world_seed ^ splitmix64(day.wrapping_add(1)), agent_id);

    let morning_tags = vec_strings(&["bladder", "hygiene", "eat", "drink", MORNING_TAG]);
    let leisure_tags = vec_strings(&LEISURE_TAGS);
    let dinner_tags = vec_strings(&["eat", "cook", "dinner", "drink", "social"]);
    let evening_tags = vec_strings(&["leisure", "fun", "rest", "social", "hygiene"]);
    // Nachts aufs Klo, Wasser trinken oder etwas essen (Notiz 0016).
    let sleep_tags = vec_strings(&[SLEEP_TAG, "bladder", "thirst", "eat"]);
    let night_tags = vec_strings(&[SLEEP_TAG, "rest", "bladder", "hygiene", "thirst", "eat"]);

    let shifts = role.shifts_for(weekday);
    let blocks = if let Some((shift, later)) = shifts.split_first() {
        let shift_jitter = draw_signed_jitter(&mut rng, shift.jitter_minutes);
        let dinner_jitter = draw_signed_jitter(&mut rng, DINNER_JITTER_MINUTES);
        let night_jitter = draw_signed_jitter(&mut rng, NIGHT_JITTER_MINUTES);

        let (work_start, mut work_end) = shift_span(shift, shift_jitter);

        // Toilette und Wasser gehören zur Arbeitszeit (Notiz 0016), dazu das
        // Personalessen im Personalraum (`staff.meal`, Notiz 0025, E1). Anderes
        // Essen (`eat`) bleibt im Arbeitsblock eine Planabweichung.
        let mut work_tags = vec_strings(&["work", "bladder", "thirst", "staff.meal"]);
        for tag in &role.duty_tags {
            if !work_tags.contains(tag) {
                work_tags.push(tag.clone());
            }
        }

        let mut out = Vec::with_capacity(8);

        // Blöcke vor der Schicht (Früh-/Tagschicht vs. Spätschicht ab > 10:00).
        if work_start <= 600 {
            let morning_duration: u16 = if shift.start_minute <= 360 { 45 } else { 60 };
            let wake_min = work_start.saturating_sub(morning_duration).max(240);
            out.push(PlanBlock {
                kind: BlockKind::Sleep,
                hardness: BlockHardness::Hard,
                start_minute: 0,
                end_minute: wake_min,
                allowed_tags: sleep_tags,
            });
            out.push(PlanBlock {
                kind: BlockKind::MorningRoutine,
                hardness: BlockHardness::Soft,
                start_minute: wake_min,
                end_minute: work_start,
                allowed_tags: morning_tags,
            });
        } else {
            let wake_jitter = draw_signed_jitter(&mut rng, OFF_DAY_WAKE_JITTER_MINUTES);
            let wake_min = (450 + wake_jitter) as u16;
            let morning_end = wake_min + 60;
            out.push(PlanBlock {
                kind: BlockKind::Sleep,
                hardness: BlockHardness::Hard,
                start_minute: 0,
                end_minute: wake_min,
                allowed_tags: sleep_tags,
            });
            out.push(PlanBlock {
                kind: BlockKind::MorningRoutine,
                hardness: BlockHardness::Soft,
                start_minute: wake_min,
                end_minute: morning_end,
                allowed_tags: morning_tags,
            });
            out.push(PlanBlock {
                kind: BlockKind::Leisure,
                hardness: BlockHardness::Open,
                start_minute: morning_end,
                end_minute: work_start,
                allowed_tags: leisure_tags.clone(),
            });
        }

        out.push(PlanBlock {
            kind: BlockKind::Work,
            hardness: BlockHardness::Hard,
            start_minute: work_start,
            end_minute: work_end,
            allowed_tags: work_tags.clone(),
        });

        // Weitere Schichten des Tages (Issue #79), dazwischen Freizeit. Ihre
        // Züge kommen nach allen anderen, damit Rollen mit einer Schicht ihre
        // Pläne behalten.
        for shift in later {
            let jitter = draw_signed_jitter(&mut rng, shift.jitter_minutes);
            let (start, end) = shift_span(shift, jitter);
            out.push(PlanBlock {
                kind: BlockKind::Leisure,
                hardness: BlockHardness::Open,
                start_minute: work_end,
                end_minute: start,
                allowed_tags: leisure_tags.clone(),
            });
            out.push(PlanBlock {
                kind: BlockKind::Work,
                hardness: BlockHardness::Hard,
                start_minute: start,
                end_minute: end,
                allowed_tags: work_tags.clone(),
            });
            work_end = end;
        }

        // Blöcke nach der Schicht: regulärer Feierabend, Spätschicht oder sehr späte Schicht.
        let dinner_start = ((1110 + dinner_jitter) as u16).max(work_end.saturating_add(30));
        if dinner_start + 90 <= 1410 {
            let dinner_end = dinner_start + 60;
            // Frühschichtler gehen etwas früher ins Bett.
            let night_base: i32 = if shift.start_minute <= 360 {
                1290
            } else {
                1350
            };
            let night_start = (night_base + night_jitter)
                .max(i32::from(dinner_end) + 30)
                .min(1410) as u16;

            out.push(PlanBlock {
                kind: BlockKind::Leisure,
                hardness: BlockHardness::Open,
                start_minute: work_end,
                end_minute: dinner_start,
                allowed_tags: leisure_tags,
            });
            out.push(PlanBlock {
                kind: BlockKind::Dinner,
                hardness: BlockHardness::Soft,
                start_minute: dinner_start,
                end_minute: dinner_end,
                allowed_tags: dinner_tags,
            });
            out.push(PlanBlock {
                kind: BlockKind::Leisure,
                hardness: BlockHardness::Open,
                start_minute: dinner_end,
                end_minute: night_start,
                allowed_tags: evening_tags,
            });
            out.push(PlanBlock {
                kind: BlockKind::Night,
                hardness: BlockHardness::Hard,
                start_minute: night_start,
                end_minute: 1440,
                allowed_tags: night_tags,
            });
        } else if work_end + 45 <= 1410 {
            let dinner_end = work_end + 45;
            out.push(PlanBlock {
                kind: BlockKind::Dinner,
                hardness: BlockHardness::Soft,
                start_minute: work_end,
                end_minute: dinner_end,
                allowed_tags: dinner_tags,
            });
            out.push(PlanBlock {
                kind: BlockKind::Night,
                hardness: BlockHardness::Hard,
                start_minute: dinner_end,
                end_minute: 1440,
                allowed_tags: night_tags,
            });
        } else {
            out.push(PlanBlock {
                kind: BlockKind::Night,
                hardness: BlockHardness::Hard,
                start_minute: work_end,
                end_minute: 1440,
                allowed_tags: night_tags,
            });
        }

        out
    } else {
        let wake_jitter = draw_signed_jitter(&mut rng, OFF_DAY_WAKE_JITTER_MINUTES);
        let dinner_jitter = draw_signed_jitter(&mut rng, DINNER_JITTER_MINUTES);
        let night_jitter = draw_signed_jitter(&mut rng, NIGHT_JITTER_MINUTES);

        let wake_min = (450 + wake_jitter).clamp(360, 600) as u16;
        let morning_end = wake_min + 60;
        let dinner_start = (1110 + dinner_jitter) as u16;
        let dinner_end = dinner_start + 60;
        let night_start = (1350 + night_jitter) as u16;

        vec![
            PlanBlock {
                kind: BlockKind::Sleep,
                hardness: BlockHardness::Hard,
                start_minute: 0,
                end_minute: wake_min,
                allowed_tags: sleep_tags,
            },
            PlanBlock {
                kind: BlockKind::MorningRoutine,
                hardness: BlockHardness::Soft,
                start_minute: wake_min,
                end_minute: morning_end,
                allowed_tags: morning_tags,
            },
            PlanBlock {
                kind: BlockKind::Leisure,
                hardness: BlockHardness::Open,
                start_minute: morning_end,
                end_minute: dinner_start,
                allowed_tags: leisure_tags,
            },
            PlanBlock {
                kind: BlockKind::Dinner,
                hardness: BlockHardness::Soft,
                start_minute: dinner_start,
                end_minute: dinner_end,
                allowed_tags: dinner_tags,
            },
            PlanBlock {
                kind: BlockKind::Leisure,
                hardness: BlockHardness::Open,
                start_minute: dinner_end,
                end_minute: night_start,
                allowed_tags: evening_tags,
            },
            PlanBlock {
                kind: BlockKind::Night,
                hardness: BlockHardness::Hard,
                start_minute: night_start,
                end_minute: 1440,
                allowed_tags: night_tags,
            },
        ]
    };

    DayPlan {
        day: Some(day),
        weekday: Some(weekday),
        blocks,
    }
}

/// Periodisches System (`SimSet::Periodic`, absolut ausgerichtet ab 04:00):
/// erzeugt für alle Agenten, deren deterministischer Tick-Versatz erreicht ist,
/// den Tagesplan des folgenden Tages.
pub fn generate_day_plans_system(
    clock: Res<Clock>,
    seed: Res<WorldSeed>,
    catalog: Res<RoleCatalog>,
    mut query: Query<(&Agent, Option<&Role>, Has<Autopilot>, &mut DayPlans)>,
) {
    if !is_planning(clock.now) {
        return;
    }
    let slot = clock.now.tick_of_day() - DAY_PLAN_START_TICK_OF_DAY;
    let tomorrow = clock.now.day() + 1;
    let world_seed = seed.0;

    query
        .iter_mut()
        .for_each(|(agent, role, autopilot, mut plans)| {
            if u64::from(agent.id.raw()) % DAY_PLAN_SPREAD_TICKS != slot {
                return;
            }
            // Der Spieler im Autopilot plant ohne eigene Rolle (`autopilot::plan_role`).
            let own = role.map(|r| r.role_id.as_str());
            let role_id = own.or(autopilot.then_some(AUTOPILOT_ROLE));
            if let Some(role_def) = role_id.and_then(|id| catalog.roles.get(id)) {
                plans.insert(generate_day_plan(world_seed, agent.id, tomorrow, role_def));
            }
        });
}

/// Beginn und Ende einer Schicht mit gezogener Abweichung; die Dauer bleibt.
fn shift_span(shift: &ShiftDef, jitter: i32) -> (u16, u16) {
    let start = (i32::from(shift.start_minute) + jitter).clamp(270, 1380) as u16;
    let len = shift.end_minute.saturating_sub(shift.start_minute).max(30);
    (start, start.saturating_add(len).min(MAX_WORK_END_MINUTE))
}

fn draw_signed_jitter(rng: &mut ChaCha8Rng, max_minutes: u16) -> i32 {
    if max_minutes == 0 {
        return 0;
    }
    let max = i32::from(max_minutes);
    let span = (max * 2 + 1) as u64;
    (rng.next_u64() % span) as i32 - max
}

fn vec_strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::SimWorld;
    use city_content::{
        MAX_EFFECTIVE_SHIFT_END_MINUTE, MAX_SHIFT_JITTER_MINUTES, MIN_EFFECTIVE_SHIFT_START_MINUTE,
        MIN_SHIFT_DURATION_MINUTES, MIN_SHIFT_GAP_MINUTES,
    };
    use proptest::prelude::*;
    use std::path::Path;

    fn plan(day: u64, blocks: &[(BlockKind, BlockHardness, u16, u16)]) -> DayPlan {
        DayPlan {
            day: Some(day),
            weekday: Some(Weekday::from_day_index(day)),
            blocks: blocks
                .iter()
                .map(|&(kind, hardness, start_minute, end_minute)| PlanBlock {
                    kind,
                    hardness,
                    start_minute,
                    end_minute,
                    allowed_tags: Vec::new(),
                })
                .collect(),
        }
    }

    /// Halten (Issue #51, Entwurf 6.3): Verlängern verkürzt oder verschluckt
    /// Folgeblöcke, Verkürzen verlängert den Folgeblock nach vorn, Ende höchstens
    /// 1410, nie vor den Beginn; ohne harten Arbeitsblock `None`. Die
    /// Wiederherstellung bringt die Folgeblöcke aus dem erzeugten Plan zurück.
    #[test]
    fn set_work_end_shifts_and_restores_following_blocks() {
        use BlockHardness::{Hard, Open, Soft};
        use BlockKind::{Dinner, Leisure, Night, Sleep, Work};
        let original = plan(
            2,
            &[
                (Sleep, Hard, 0, 360),
                (Work, Hard, 360, 780),
                (Leisure, Open, 780, 1080),
                (Dinner, Soft, 1080, 1140),
                (Night, Hard, 1140, 1440),
            ],
        );
        let spans = |p: &DayPlan| -> Vec<(BlockKind, u16, u16)> {
            p.blocks
                .iter()
                .map(|b| (b.kind, b.start_minute, b.end_minute))
                .collect()
        };
        // Verlängern: der Folgeblock beginnt später.
        let mut p = original.clone();
        assert_eq!(p.set_work_end(779, 790), Some(780));
        assert_eq!(spans(&p)[1..3], [(Work, 360, 790), (Leisure, 790, 1080)]);
        // Weiter verlängern: Freizeit verschluckt, Abendessen verkürzt.
        assert_eq!(p.set_work_end(785, 1100), Some(790));
        assert_eq!(
            spans(&p)[1..],
            [(Work, 360, 1100), (Dinner, 1100, 1140), (Night, 1140, 1440)]
        );
        // Freigabe: Ende zurück auf 795, Folgeblöcke aus dem erzeugten Plan.
        assert_eq!(p.set_work_end(779, 795), Some(1100));
        p.restore_after(&original, 795);
        assert_eq!(
            spans(&p),
            [
                (Sleep, 0, 360),
                (Work, 360, 795),
                (Leisure, 795, 1080),
                (Dinner, 1080, 1140),
                (Night, 1140, 1440),
            ]
        );
        // Ganz zurück: gleich dem erzeugten Plan.
        assert_eq!(p.set_work_end(500, 780), Some(795));
        p.restore_after(&original, 780);
        assert_eq!(p, original);
        // Verkürzen verlängert den Folgeblock nach vorn.
        let mut p = original.clone();
        assert_eq!(p.set_work_end(400, 700), Some(780));
        assert_eq!(spans(&p)[1..3], [(Work, 360, 700), (Leisure, 700, 1080)]);
        // Grenzen: höchstens 1410, nie vor den Beginn.
        let mut p = original.clone();
        assert_eq!(p.set_work_end(400, 1439), Some(780));
        assert_eq!(spans(&p)[1..], [(Work, 360, 1410), (Night, 1410, 1440)]);
        let mut p = original.clone();
        assert_eq!(p.set_work_end(400, 100), Some(780));
        assert_eq!(spans(&p)[1..3], [(Work, 360, 361), (Leisure, 361, 1080)]);
        // Kein harter Arbeitsblock bei der Minute.
        let mut p = original.clone();
        assert_eq!(p.set_work_end(800, 900), None);
        assert_eq!(p, original);
        let mut soft = plan(2, &[(Work, Soft, 0, 600), (Leisure, Open, 600, 1440)]);
        assert_eq!(soft.set_work_end(10, 700), None);
    }

    /// Der Arbeitsblock bekommt andere Zeiten, der Plan bleibt lückenlos; was davor keinen
    /// Platz mehr hat, entfällt.
    #[test]
    fn set_work_hours_keeps_the_plan_contiguous() {
        use BlockHardness::{Hard, Open, Soft};
        use BlockKind::{Leisure, MorningRoutine, Night, Sleep, Work};
        let base = plan(
            3,
            &[
                (Sleep, Hard, 0, 420),
                (MorningRoutine, Soft, 420, 480),
                (Work, Hard, 480, 1080),
                (Leisure, Open, 1080, 1380),
                (Night, Hard, 1380, 1440),
            ],
        );
        for (start, end, blocks) in [
            (480, 1080, 5),
            (600, 1080, 5),
            (430, 900, 5),
            (400, 1080, 4),
        ] {
            let mut plan = base.clone();
            plan.set_work_hours(start, end);
            assert_eq!(plan.blocks.len(), blocks, "{start}–{end}");
            let work = plan.blocks.iter().find(|b| b.kind == Work).unwrap();
            assert_eq!((work.start_minute, work.end_minute), (start, end));
            assert_plan_is_contiguous_and_monotonic(&plan);
        }
        let mut free = plan(4, &[(Sleep, Hard, 0, 480), (Leisure, Open, 480, 1440)]);
        let before = free.clone();
        free.set_work_hours(480, 1080);
        assert_eq!(free, before, "ohne Arbeit ändert sich nichts");
    }

    /// Nächster Schichtbeginn über die Tagesgrenze; eine Schicht über
    /// Mitternacht beginnt nicht um 00:00 neu, ein weicher Arbeitsblock zählt
    /// nicht (Notiz 0012).
    #[test]
    fn next_shift_start_spans_days_and_skips_continuations() {
        use BlockHardness::{Hard, Open, Soft};
        use BlockKind::{Leisure, Night, Sleep, Work};
        let plans = DayPlans {
            current: plan(
                3,
                &[
                    (Sleep, Hard, 0, 360),
                    (Work, Hard, 480, 960),
                    (Leisure, Open, 960, 1320),
                    (Work, Hard, 1320, 1440),
                ],
            ),
            next: plan(
                4,
                &[
                    (Work, Hard, 0, 120),
                    (Sleep, Hard, 120, 600),
                    (Work, Soft, 600, 700),
                    (Work, Hard, 700, 1440),
                ],
            ),
        };
        assert_eq!(
            plans.next_shift_start(SimTime::at(3, 2, 0)),
            Some(SimTime::at(3, 8, 0))
        );
        assert_eq!(
            plans.next_shift_start(SimTime::at(3, 8, 0)),
            Some(SimTime::at(3, 22, 0)),
            "genau zu Schichtbeginn zählt die nächste Schicht"
        );
        assert_eq!(
            plans.next_shift_start(SimTime::at(3, 23, 0)),
            Some(SimTime::at(4, 11, 40)),
            "00:00 setzt die Nachtschicht fort, 10:00 ist nur weich"
        );
        assert_eq!(plans.next_shift_start(SimTime::at(4, 12, 0)), None);
        let free = DayPlans {
            current: plan(3, &[(Sleep, Hard, 0, 600), (Night, Hard, 600, 1440)]),
            next: DayPlan::default(),
        };
        assert_eq!(free.next_shift_start(SimTime::at(3, 0, 0)), None);
    }

    /// Notiz 0014: Die Schlafenszeit reicht vom Nachtblock über Mitternacht
    /// bis zum Ende des Schlafblocks; weiche Blöcke und Tagesblöcke zählen nicht.
    #[test]
    fn bedtime_end_spans_midnight() {
        use BlockHardness::{Hard, Open, Soft};
        use BlockKind::{Leisure, MorningRoutine, Night, Sleep, Work};
        let plans = DayPlans {
            current: plan(
                3,
                &[
                    (Sleep, Hard, 0, 420),
                    (MorningRoutine, Soft, 420, 480),
                    (Leisure, Open, 480, 1350),
                    (Night, Hard, 1350, 1440),
                ],
            ),
            next: plan(
                4,
                &[
                    (Sleep, Hard, 0, 255),
                    (MorningRoutine, Soft, 255, 300),
                    (Work, Hard, 300, 780),
                    (Night, Soft, 780, 1440),
                ],
            ),
        };
        let end = |d, h, m| plans.bedtime_end(SimTime::at(d, h, m));
        assert_eq!(end(3, 2, 0), Some(SimTime::at(3, 7, 0)));
        assert_eq!(end(3, 23, 0), Some(SimTime::at(4, 4, 15)));
        assert_eq!(end(4, 1, 0), Some(SimTime::at(4, 4, 15)));
        assert_eq!(end(3, 7, 0), None, "Morgenroutine");
        assert_eq!(end(3, 12, 0), None, "Freizeit");
        assert_eq!(end(4, 20, 0), None, "weicher Nachtblock");
        assert_eq!(end(5, 1, 0), None, "kein Plan");
        let last = DayPlans {
            current: plan(3, &[(Leisure, Open, 0, 1350), (Night, Hard, 1350, 1440)]),
            next: DayPlan::default(),
        };
        assert_eq!(
            last.bedtime_end(SimTime::at(3, 23, 0)),
            Some(SimTime::at(4, 0, 0)),
            "ohne Plan für morgen endet die Schlafenszeit um Mitternacht"
        );
    }

    fn repo_registry() -> Registry {
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
    }

    fn assert_plan_is_contiguous_and_monotonic(plan: &DayPlan) {
        assert!(!plan.blocks.is_empty());
        assert_eq!(plan.blocks.first().unwrap().start_minute, 0);
        assert_eq!(plan.blocks.last().unwrap().end_minute, 1440);
        for pair in plan.blocks.windows(2) {
            assert_eq!(pair[0].end_minute, pair[1].start_minute);
        }
        for block in &plan.blocks {
            assert!(
                block.start_minute < block.end_minute,
                "ungültiger Block: {block:?}"
            );
        }
    }

    /// Snapshot-Test (Abnahme #8): Tagespläne von drei Agenten (Bäcker, Pendler, Rentner)
    /// mit festem Seed über eine vollständige Woche (7 Spieltage).
    #[test]
    fn weekly_day_plans_snapshot_for_three_agents() {
        let reg = repo_registry();
        let seed = 42u64;
        let agents = [
            (AgentId(1), "baker"),
            (AgentId(2), "commuter"),
            (AgentId(3), "retiree"),
        ];

        let mut lines = Vec::new();
        for (id, role_id) in agents {
            let role = &reg.roles[role_id];
            lines.push(format!("=== {id} ({role_id}) ==="));
            for day in 0..7 {
                let plan = generate_day_plan(seed, id, day, role);
                assert_plan_is_contiguous_and_monotonic(&plan);
                lines.push(plan.format_summary());
            }
        }
        let actual = lines.join("\n");

        // Fester Wochen-Snapshot für Seed 42 (Änderungen an der Planlogik werden
        // unmittelbar als Diff sichtbar).
        let expected = "\
=== agent#1 (baker) ===
Tag 1 (Monday): 00:00-04:16 Schlaf(hart) | 04:16-05:01 Morgen(weich) | 05:01-13:01 Arbeit(hart) | 13:01-18:45 Freizeit(offen) | 18:45-19:45 Abendessen(weich) | 19:45-21:29 Freizeit(offen) | 21:29-24:00 Nacht(hart)
Tag 2 (Tuesday): 00:00-04:21 Schlaf(hart) | 04:21-05:06 Morgen(weich) | 05:06-13:06 Arbeit(hart) | 13:06-18:44 Freizeit(offen) | 18:44-19:44 Abendessen(weich) | 19:44-21:25 Freizeit(offen) | 21:25-24:00 Nacht(hart)
Tag 3 (Wednesday): 00:00-04:22 Schlaf(hart) | 04:22-05:07 Morgen(weich) | 05:07-13:07 Arbeit(hart) | 13:07-18:18 Freizeit(offen) | 18:18-19:18 Abendessen(weich) | 19:18-21:20 Freizeit(offen) | 21:20-24:00 Nacht(hart)
Tag 4 (Thursday): 00:00-04:17 Schlaf(hart) | 04:17-05:02 Morgen(weich) | 05:02-13:02 Arbeit(hart) | 13:02-18:24 Freizeit(offen) | 18:24-19:24 Abendessen(weich) | 19:24-21:35 Freizeit(offen) | 21:35-24:00 Nacht(hart)
Tag 5 (Friday): 00:00-04:22 Schlaf(hart) | 04:22-05:07 Morgen(weich) | 05:07-13:07 Arbeit(hart) | 13:07-18:37 Freizeit(offen) | 18:37-19:37 Abendessen(weich) | 19:37-21:15 Freizeit(offen) | 21:15-24:00 Nacht(hart)
Tag 6 (Saturday): 00:00-04:14 Schlaf(hart) | 04:14-04:59 Morgen(weich) | 04:59-12:59 Arbeit(hart) | 12:59-18:21 Freizeit(offen) | 18:21-19:21 Abendessen(weich) | 19:21-21:38 Freizeit(offen) | 21:38-24:00 Nacht(hart)
Tag 7 (Sunday): 00:00-05:05 Schlaf(hart) | 05:05-05:50 Morgen(weich) | 05:50-10:50 Arbeit(hart) | 10:50-18:17 Freizeit(offen) | 18:17-19:17 Abendessen(weich) | 19:17-21:20 Freizeit(offen) | 21:20-24:00 Nacht(hart)
=== agent#2 (commuter) ===
Tag 1 (Monday): 00:00-06:57 Schlaf(hart) | 06:57-07:57 Morgen(weich) | 07:57-16:27 Arbeit(hart) | 16:27-18:44 Freizeit(offen) | 18:44-19:44 Abendessen(weich) | 19:44-22:11 Freizeit(offen) | 22:11-24:00 Nacht(hart)
Tag 2 (Tuesday): 00:00-06:59 Schlaf(hart) | 06:59-07:59 Morgen(weich) | 07:59-16:29 Arbeit(hart) | 16:29-18:34 Freizeit(offen) | 18:34-19:34 Abendessen(weich) | 19:34-22:10 Freizeit(offen) | 22:10-24:00 Nacht(hart)
Tag 3 (Wednesday): 00:00-06:55 Schlaf(hart) | 06:55-07:55 Morgen(weich) | 07:55-16:25 Arbeit(hart) | 16:25-18:20 Freizeit(offen) | 18:20-19:20 Abendessen(weich) | 19:20-22:42 Freizeit(offen) | 22:42-24:00 Nacht(hart)
Tag 4 (Thursday): 00:00-06:52 Schlaf(hart) | 06:52-07:52 Morgen(weich) | 07:52-16:22 Arbeit(hart) | 16:22-18:24 Freizeit(offen) | 18:24-19:24 Abendessen(weich) | 19:24-22:42 Freizeit(offen) | 22:42-24:00 Nacht(hart)
Tag 5 (Friday): 00:00-06:52 Schlaf(hart) | 06:52-07:52 Morgen(weich) | 07:52-16:22 Arbeit(hart) | 16:22-18:35 Freizeit(offen) | 18:35-19:35 Abendessen(weich) | 19:35-22:21 Freizeit(offen) | 22:21-24:00 Nacht(hart)
Tag 6 (Saturday): 00:00-07:44 Schlaf(hart) | 07:44-08:44 Morgen(weich) | 08:44-18:35 Freizeit(offen) | 18:35-19:35 Abendessen(weich) | 19:35-22:37 Freizeit(offen) | 22:37-24:00 Nacht(hart)
Tag 7 (Sunday): 00:00-07:35 Schlaf(hart) | 07:35-08:35 Morgen(weich) | 08:35-18:32 Freizeit(offen) | 18:32-19:32 Abendessen(weich) | 19:32-22:48 Freizeit(offen) | 22:48-24:00 Nacht(hart)
=== agent#3 (retiree) ===
Tag 1 (Monday): 00:00-07:22 Schlaf(hart) | 07:22-08:22 Morgen(weich) | 08:22-18:32 Freizeit(offen) | 18:32-19:32 Abendessen(weich) | 19:32-22:40 Freizeit(offen) | 22:40-24:00 Nacht(hart)
Tag 2 (Tuesday): 00:00-07:31 Schlaf(hart) | 07:31-08:31 Morgen(weich) | 08:31-18:26 Freizeit(offen) | 18:26-19:26 Abendessen(weich) | 19:26-22:18 Freizeit(offen) | 22:18-24:00 Nacht(hart)
Tag 3 (Wednesday): 00:00-07:35 Schlaf(hart) | 07:35-08:35 Morgen(weich) | 08:35-18:16 Freizeit(offen) | 18:16-19:16 Abendessen(weich) | 19:16-22:23 Freizeit(offen) | 22:23-24:00 Nacht(hart)
Tag 4 (Thursday): 00:00-07:34 Schlaf(hart) | 07:34-08:34 Morgen(weich) | 08:34-18:44 Freizeit(offen) | 18:44-19:44 Abendessen(weich) | 19:44-22:15 Freizeit(offen) | 22:15-24:00 Nacht(hart)
Tag 5 (Friday): 00:00-07:25 Schlaf(hart) | 07:25-08:25 Morgen(weich) | 08:25-18:43 Freizeit(offen) | 18:43-19:43 Abendessen(weich) | 19:43-22:13 Freizeit(offen) | 22:13-24:00 Nacht(hart)
Tag 6 (Saturday): 00:00-07:21 Schlaf(hart) | 07:21-08:21 Morgen(weich) | 08:21-18:32 Freizeit(offen) | 18:32-19:32 Abendessen(weich) | 19:32-22:41 Freizeit(offen) | 22:41-24:00 Nacht(hart)
Tag 7 (Sunday): 00:00-07:16 Schlaf(hart) | 07:16-08:16 Morgen(weich) | 08:16-18:32 Freizeit(offen) | 18:32-19:32 Abendessen(weich) | 19:32-22:32 Freizeit(offen) | 22:32-24:00 Nacht(hart)";

        assert_eq!(actual, expected);
    }

    #[test]
    fn same_seed_identical_and_other_seed_varies_within_bounds() {
        let reg = repo_registry();
        let baker = &reg.roles["baker"];
        let shift = baker.shift_for(Weekday::Monday).unwrap();

        let p1 = generate_day_plan(100, AgentId(5), 0, baker);
        let p2 = generate_day_plan(100, AgentId(5), 0, baker);
        assert_eq!(p1, p2);

        let mut seen_work_starts = std::collections::BTreeSet::new();
        for seed in 1u64..60 {
            let plan = generate_day_plan(seed, AgentId(5), 0, baker);
            let work = plan
                .blocks
                .iter()
                .find(|b| b.kind == BlockKind::Work)
                .expect("Bäcker hat montags Schicht");
            let diff = work.start_minute.abs_diff(shift.start_minute);
            assert!(
                diff <= shift.jitter_minutes,
                "Abweichung {diff} min überschreitet ±{} min",
                shift.jitter_minutes
            );
            assert_eq!(
                work.end_minute - work.start_minute,
                shift.end_minute - shift.start_minute
            );
            seen_work_starts.insert(work.start_minute);
        }
        assert!(
            seen_work_starts.len() > 1,
            "verschiedene Seeds müssen Startzeiten variieren"
        );
    }

    #[test]
    fn generation_at_04_00_is_staggered_aligned_and_fast_path_equivalent() {
        let reg = repo_registry();

        // Gestaffelte Erzeugung prüfen: Agent 0 erzeugt bei 04:00+0, Agent 5 bei 04:00+5.
        let mut sim = SimWorld::new(77, &reg);
        let a0 = sim
            .spawn_agent_with_role(AgentId(0), "baker", None)
            .unwrap();
        let a5 = sim
            .spawn_agent_with_role(AgentId(5), "commuter", None)
            .unwrap();

        let plans = |sim: &SimWorld, e: Entity| sim.world().get::<DayPlans>(e).unwrap().clone();

        // Ab dem Spawn gibt es den Plan für heute, aber noch keinen für morgen.
        sim.run_until(SimTime::at(0, 4, 0), true);
        for e in [a0, a5] {
            assert!(plans(&sim, e).for_day(0).is_some());
            assert!(plans(&sim, e).for_day(1).is_none());
        }

        // Nach genau 1 Tick (04:00 + 0 verarbeitet): a0 hat den Plan für Tag 1, a5 noch nicht.
        sim.step();
        assert!(plans(&sim, a0).for_day(1).is_some());
        assert!(plans(&sim, a5).for_day(1).is_none());

        // Nach dem 04:00-Fenster haben beide den Plan für morgen.
        sim.run_until(SimTime::at(0, 4, 1), true);
        assert!(plans(&sim, a5).for_day(1).is_some());

        // Keine Nachtlücke: Tag 1 um 02:00 liefert den Schlafblock aus dem Plan für Tag 1.
        let night = plans(&sim, a0)
            .block_at(SimTime::at(1, 2, 0))
            .cloned()
            .expect("um 02:00 muss ein Planblock gelten");
        assert_eq!(night.kind, BlockKind::Sleep);

        // Am Folgetag nach 04:00: Pläne für Tag 1 und 2, Tag 0 ist verworfen.
        sim.run_until(SimTime::at(1, 4, 1), true);
        for e in [a0, a5] {
            let p = plans(&sim, e);
            assert_eq!(p.current.day, Some(1));
            assert_eq!(p.next.day, Some(2));
        }

        // Voller Lauf vs. Ereignissprung über 2 Spieltage inkl. zweimal 04:00-Erzeugung:
        let run = |fast: bool| {
            let mut s = SimWorld::new(123, &reg);
            s.spawn_agent_with_role(AgentId(1), "baker", None).unwrap();
            s.spawn_agent_with_role(AgentId(2), "shopkeeper", None)
                .unwrap();
            s.spawn_agent_with_role(AgentId(3), "commuter", None)
                .unwrap();
            s.spawn_agent_with_role(AgentId(4), "retiree", None)
                .unwrap();
            s.spawn_agent_with_role(AgentId(5), "unemployed", None)
                .unwrap();
            s.run_until(SimTime::at(2, 6, 0), fast);
            s.state_hash()
        };
        assert_eq!(run(false), run(true));
    }

    #[test]
    fn agent_spawned_after_04_00_receives_todays_and_tomorrows_plan() {
        let reg = repo_registry();
        let mut sim = SimWorld::new(55, &reg);
        sim.run_until(SimTime::at(0, 8, 0), true);

        let late_baker = sim
            .spawn_agent_with_role(AgentId(1), "baker", None)
            .unwrap();
        let plans = sim.world().get::<DayPlans>(late_baker).unwrap();
        let block = plans
            .block_at(SimTime::at(0, 8, 0))
            .expect("Bäcker um 08:00 muss sofort einen gültigen Block haben");
        assert_eq!(block.kind, BlockKind::Work);
        // Der 04:00-Slot ist vorbei, also gibt es auch schon den Plan für morgen.
        assert!(plans.for_day(1).is_some());
    }

    /// Jeder Rollen-Agent hat zu jeder Zeit einen Planblock, auch nachts
    /// zwischen 00:00 und dem 04:00-Slot.
    #[test]
    fn every_role_agent_has_a_block_at_all_times() {
        let reg = repo_registry();
        let mut sim = SimWorld::new(9, &reg);
        let roles = ["baker", "shopkeeper", "commuter", "retiree", "unemployed"];
        let agents: Vec<Entity> = (0..20u32)
            .map(|i| {
                sim.spawn_agent_with_role(AgentId(i), roles[i as usize % roles.len()], None)
                    .unwrap()
            })
            .collect();
        let end = SimTime::at(4, 0, 0);
        let mut t = SimTime(0);
        while t < end {
            sim.run_until(t + 1, true);
            for &e in &agents {
                assert!(
                    sim.world()
                        .get::<DayPlans>(e)
                        .unwrap()
                        .block_at(t)
                        .is_some(),
                    "kein Planblock um {t:?}"
                );
            }
            t = t + 5 * SimTime::TICKS_PER_MINUTE;
        }
    }

    #[test]
    fn insert_keeps_the_two_latest_days() {
        let plan = |day| DayPlan {
            day: Some(day),
            weekday: None,
            blocks: vec![],
        };
        let mut p = DayPlans::default();
        p.insert(plan(3));
        assert_eq!((p.current.day, p.next.day), (Some(3), None));
        p.insert(plan(4));
        assert_eq!((p.current.day, p.next.day), (Some(3), Some(4)));
        p.insert(plan(5));
        assert_eq!((p.current.day, p.next.day), (Some(4), Some(5)));
        // Gleicher Tag ersetzt.
        p.insert(plan(5));
        assert_eq!((p.current.day, p.next.day), (Some(4), Some(5)));
        // Review #23: Ein Plan ohne Tag verdrängt keinen gültigen Plan.
        p.insert(DayPlan::default());
        assert_eq!((p.current.day, p.next.day), (Some(4), Some(5)));
    }

    #[test]
    fn unknown_role_is_rejected_without_spawning_agent() {
        let reg = repo_registry();
        let mut sim = SimWorld::new(1, &reg);
        let err = sim
            .spawn_agent_with_role(AgentId(1), "bakery", None)
            .unwrap_err();
        assert_eq!(err, RoleError::UnknownRole("bakery".into()));
        assert_eq!(sim.agent_count(), 0);
    }

    fn split_role(shifts: &[(u16, u16, u16)]) -> RoleDef {
        let shifts = shifts.iter().map(|&(start, end, jitter)| ShiftDef {
            days: Weekday::ALL.to_vec(),
            start_minute: start,
            end_minute: end,
            jitter_minutes: jitter,
        });
        RoleDef {
            id: "split".into(),
            shifts: shifts.collect(),
            ..repo_registry().roles["baker"].clone()
        }
    }

    /// Eine zweite Schicht (Issue #79) ändert nur, was zwischen erster Schicht
    /// und Abendessen liegt: Alle Züge der ersten bleiben.
    #[test]
    fn second_shift_keeps_the_draws_of_the_first() {
        use BlockKind::{Leisure, Work};
        let one = split_role(&[(420, 540, 10)]);
        let two = split_role(&[(900, 1020, 10), (420, 540, 10)]);
        let mut starts = std::collections::BTreeSet::new();
        for day in 0..30 {
            let [one, two] = [&one, &two].map(|r| generate_day_plan(7, AgentId(3), day, r).blocks);
            assert_eq!(two[..3], one[..3], "bis zum Ende der ersten Schicht");
            assert_eq!(two[6..], one[4..], "ab dem Abendessen");
            let kinds: Vec<_> = two[2..6].iter().map(|b| b.kind).collect();
            assert_eq!(kinds, [Work, Leisure, Work, Leisure]);
            assert_eq!(two[4].allowed_tags, two[2].allowed_tags);
            assert_eq!(two[4].hardness, BlockHardness::Hard);
            assert_eq!(two[4].end_minute - two[4].start_minute, 120);
            starts.insert(two[4].start_minute);
        }
        assert!(starts.len() > 5, "{starts:?}");
        assert!(starts.iter().all(|s| (890..=910).contains(s)), "{starts:?}");
    }

    proptest! {
        /// Zwei gültige Schichten am Tag (Issue #79): lückenlos, beide mit
        /// ihrer Dauer, dazwischen der Mindestabstand.
        #[test]
        fn two_valid_shifts_produce_contiguous_plan(
            jitters in (0u16..=MAX_SHIFT_JITTER_MINUTES, 0u16..=MAX_SHIFT_JITTER_MINUTES),
            early in 0u16..300,
            durations in (MIN_SHIFT_DURATION_MINUTES..=300u16, MIN_SHIFT_DURATION_MINUTES..=300u16),
            wait in 0u16..200,
            seed in any::<u64>(),
            day in 0u64..14,
        ) {
            let first = MIN_EFFECTIVE_SHIFT_START_MINUTE + jitters.0 + early;
            let first_end = first + durations.0;
            let second = first_end + jitters.0 + jitters.1 + MIN_SHIFT_GAP_MINUTES + wait;
            let second_end = second + durations.1;
            prop_assume!(second_end + jitters.1 <= MAX_EFFECTIVE_SHIFT_END_MINUTE);
            let role = split_role(&[(first, first_end, jitters.0), (second, second_end, jitters.1)]);
            prop_assert!(role.validate().is_ok());

            let plan = generate_day_plan(seed, AgentId(1), day, &role);
            assert_plan_is_contiguous_and_monotonic(&plan);
            let work: Vec<_> = plan.blocks.iter().filter(|b| b.kind == BlockKind::Work).collect();
            prop_assert_eq!(work.len(), 2);
            for (block, (start, end, jitter)) in work.iter().zip([
                (first, first_end, jitters.0),
                (second, second_end, jitters.1),
            ]) {
                prop_assert_eq!(block.end_minute - block.start_minute, end - start);
                prop_assert!(block.start_minute.abs_diff(start) <= jitter);
            }
            prop_assert!(work[1].start_minute - work[0].end_minute >= MIN_SHIFT_GAP_MINUTES);
        }

        /// Property-Test (Review #22): Jede von `RoleDef::validate` akzeptierte Schicht
        /// (inkl. Spätschichten bis 23:30) ergibt einen lückenlosen, streng aufsteigenden
        /// Tagesplan mit exakter Schichtdauer.
        #[test]
        fn every_valid_shift_produces_contiguous_monotonic_plan(
            jitter in 0u16..=MAX_SHIFT_JITTER_MINUTES,
            start in MIN_EFFECTIVE_SHIFT_START_MINUTE..=MAX_EFFECTIVE_SHIFT_END_MINUTE,
            duration in MIN_SHIFT_DURATION_MINUTES..=720u16,
            seed in any::<u64>(),
            agent in 0u32..1000,
            day in 0u64..14,
        ) {
            let end = start.saturating_add(duration);
            let role = RoleDef {
                id: "custom".into(),
                name: "Test".into(),
                workplace_kind: Some("shop".into()),
                workplace_place: None,
                fixed_hours: true,
                shifts: vec![ShiftDef {
                    days: Weekday::ALL.to_vec(),
                    start_minute: start,
                    end_minute: end,
                    jitter_minutes: jitter,
                }],
                duty_tags: vec!["work.test".into()],
                staff_access: vec![],
                weekly_wage: 0,
                income: Default::default(),
                sick_pay: Default::default(),
                age_range: (18, 64),
                gear_bag: false,
            };
            prop_assume!(role.validate().is_ok());

            let plan = generate_day_plan(seed, AgentId(agent), day, &role);
            prop_assert!(!plan.blocks.is_empty());
            prop_assert_eq!(plan.blocks.first().unwrap().start_minute, 0);
            prop_assert_eq!(plan.blocks.last().unwrap().end_minute, 1440);
            for pair in plan.blocks.windows(2) {
                prop_assert_eq!(pair[0].end_minute, pair[1].start_minute);
            }
            for block in &plan.blocks {
                prop_assert!(block.start_minute < block.end_minute);
            }
            let work = plan.blocks.iter().find(|b| b.kind == BlockKind::Work).unwrap();
            prop_assert_eq!(work.end_minute - work.start_minute, end - start);
            prop_assert!(work.start_minute.abs_diff(start) <= jitter);
        }
    }
}
