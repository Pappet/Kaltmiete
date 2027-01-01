//! LOD-Kennzahlen (Issue #120) aus den Zählern der Zuweisung und der Körperwege
//! (Statistik, nicht im Hash), dazu die Erwartung „Festhänger“ (Issue #121).

use crate::Violation;
use crate::context::RunContext;
use city_content::Expectation;
use city_core::{AgentId, PlaceId, SimTime};
use city_sim::{LodStats, NavStats, SimWorld, StuckKind};
use serde::Serialize;

/// LOD-Zuweisung eines Spieltags (Issue #120).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LodMetrics {
    /// Ticks dieses Tages mit mindestens einem Agenten in LOD 0.
    pub full_ticks: u64,
    /// Auf- und Abstufungen dieses Tages.
    pub promotions: u64,
    pub demotions: u64,
    /// Aufstufungen mitten auf einer Kante.
    pub promoted_en_route: u64,
    /// Größter waagerechter Abstand beim Aufstufen unterwegs zwischen dem
    /// Punkt aus LOD 2 und dem Körper, in mm seit dem Start.
    pub max_promote_offset_mm: u64,
    /// Größter Verzug eines Körpers hinter der Simulation, in Ticks seit dem
    /// Start.
    pub max_lag_ticks: u64,
    /// Wege, die Körper an diesem Tag gingen, auf Kanten und im Raum zu einem
    /// Slot.
    pub walks: u64,
    /// Festhänger dieses Tages (Issue #121): Körper gingen durch Wände,
    /// sprangen oder kamen weit nach ihrem Agenten an.
    pub stuck: u64,
    /// Unerreichbare Anfänge und Ziele, durch einen Punkt daneben ersetzt.
    pub displaced: u64,
    /// Wege Untätiger, die jemandem auswichen.
    pub sidesteps: u64,
    /// Wege Untätiger nach Hause, die ein Abbruch auf der Kante stehen ließ.
    pub sent_home: u64,
}

impl LodMetrics {
    /// CSV-Zeilen als (Kennzahl, Schlüssel, Wert), nur an Tagen, an denen LOD 0 vorkam.
    pub(crate) fn csv_rows(&self) -> Vec<(&'static str, &'static str, u64)> {
        if (self.full_ticks, self.promotions, self.demotions) == (0, 0, 0) {
            return Vec::new();
        }
        vec![
            ("lod0_ticks", "", self.full_ticks),
            ("lod0_aufgestuft", "", self.promotions),
            ("lod0_abgestuft", "", self.demotions),
            ("lod0_aufgestuft_unterwegs", "", self.promoted_en_route),
            ("lod0_abstand_max_mm", "", self.max_promote_offset_mm),
            ("lod0_verzug_max_ticks", "", self.max_lag_ticks),
            ("lod0_wege", "", self.walks),
            ("lod0_festhaenger", "", self.stuck),
            ("lod0_versetzt", "", self.displaced),
            ("lod0_ausgewichen", "", self.sidesteps),
            ("lod0_heimgegangen", "", self.sent_home),
        ]
    }

    /// Kennzahlen des Tages, an dessen Beginn die Zähler auf `before` standen und
    /// an dessen Ende auf `now`.
    pub(crate) fn since(
        (before, nav_before): &(LodStats, NavStats),
        (now, nav): &(LodStats, NavStats),
    ) -> Self {
        Self {
            full_ticks: now.full_ticks - before.full_ticks,
            promotions: now.promotions - before.promotions,
            demotions: now.demotions - before.demotions,
            promoted_en_route: now.promoted_en_route - before.promoted_en_route,
            max_promote_offset_mm: now.max_promote_offset_mm,
            max_lag_ticks: nav.max_lag_ticks,
            walks: walks(nav) - walks(nav_before),
            stuck: nav.stuck() - nav_before.stuck(),
            displaced: nav.displaced - nav_before.displaced,
            sidesteps: nav.sidesteps - nav_before.sidesteps,
            sent_home: nav.sent_home - nav_before.sent_home,
        }
    }
}

/// Wege der Körper seit dem Start, ohne die Untätiger.
const fn walks(stats: &NavStats) -> u64 {
    stats.edges + stats.inner
}

/// Festhänger des Spieltags, der um `end` endet und an dessen Beginn die Zähler
/// auf `before` standen: ein Verstoß für alle zusammen, mit Ort, Agent und Zeit
/// des letzten, und einer, wenn Körper weniger als `min_walks` Wege gingen.
pub(crate) fn check_stuck_bodies(
    before: &NavStats,
    stats: &NavStats,
    min_walks: u32,
    end: SimTime,
    label: &impl Fn(AgentId) -> String,
    place_key: &impl Fn(PlaceId) -> String,
) -> Vec<Violation> {
    let rule = Expectation::NoStuckBodies {
        min_walks_per_day: min_walks,
    };
    let violation = |at, agent, message| Violation {
        day: end.day(),
        at,
        agent,
        rule: rule.rule().into(),
        message,
    };
    let mut out = Vec::new();
    let stuck = stats.stuck() - before.stuck();
    if stuck > 0 {
        let (at, agent, last) = match stats.last_stuck {
            Some(s) => {
                let what = match s.kind {
                    StuckKind::Fallback => "kein Weg",
                    StuckKind::Resync => "umgesetzt",
                    StuckKind::Late => "zu spät",
                };
                let last = format!("; zuletzt {what} in `{}`", place_key(s.place));
                (s.at, Some(label(s.agent)), last)
            }
            None => (end, None, String::new()),
        };
        let message = format!(
            "{stuck} Festhänger: {} Ersatzstrecken, {} Abgleiche, {} Verspätungen{last}",
            stats.fallbacks - before.fallbacks,
            stats.resyncs - before.resyncs,
            stats.late - before.late
        );
        out.push(violation(at, agent, message));
    }
    let walks = walks(stats) - walks(before);
    if walks < u64::from(min_walks) {
        let message = format!("Körper gehen {walks} Wege, erwartet sind mindestens {min_walks}");
        out.push(violation(end, None, message));
    }
    out
}

/// Misst LOD 0 je Tag und prüft die Erwartung „Festhänger“.
pub(crate) struct LodLog {
    min_walks: Vec<u32>,
    /// Zähler am Ende des Vortags.
    before: (LodStats, NavStats),
}

impl LodLog {
    pub(crate) fn new(expectations: &[Expectation], sim: &SimWorld) -> Self {
        let min_walks = expectations.iter().filter_map(|e| match e {
            Expectation::NoStuckBodies { min_walks_per_day } => Some(*min_walks_per_day),
            _ => None,
        });
        Self {
            min_walks: min_walks.collect(),
            before: (sim.lod_stats(), sim.nav_stats()),
        }
    }

    pub(crate) fn day_end(
        &mut self,
        ctx: &RunContext,
        sim: &SimWorld,
        violations: &mut Vec<Violation>,
    ) -> LodMetrics {
        let now = (sim.lod_stats(), sim.nav_stats());
        let label = |id| ctx.label(id);
        let place_key = |place| ctx.place_key(place);
        for &min in &self.min_walks {
            let (before, stats) = (&self.before.1, &now.1);
            let found = check_stuck_bodies(before, stats, min, sim.now(), &label, &place_key);
            violations.extend(found);
        }
        let metrics = LodMetrics::since(&self.before, &now);
        self.before = now;
        metrics
    }
}
