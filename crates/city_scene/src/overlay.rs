//! Texte des Debug-Overlays als reine Funktionen (Issue #124).

use crate::{SceneCounters, SceneLayout, activity, clock_text, clock_text_seconds};
use city_content::Registry;
use city_core::{AgentId, PlaceId, SimTime};
use city_sim::scheduler::AgentIndex;
use city_sim::{
    ActiveInteraction, CurrentTask, Identity, LodLevel, NavStats, Role, SimWorld, TaskPhase,
};

/// Was das Overlay zeigt. Uhr, Zeitfaktor und Schnitt sind Texte der Ansicht.
#[derive(Clone, Copy, Debug)]
pub struct OverlayData<'a> {
    pub clock: &'a str,
    pub speed: &'a str,
    pub cut: &'a str,
    pub counters: SceneCounters,
    pub tick: u64,
    /// Mittel und 1-%-Tief der letzten zehn Sekunden.
    pub fps: Option<(f32, f32)>,
    /// Text aus [`stuck_text`].
    pub stuck: Option<&'a str>,
}

/// Beide Zeilen des Overlays. Die zweite ist leer, wenn Bildrate und Festhänger
/// fehlen.
pub fn overlay_lines(d: &OverlayData) -> [String; 2] {
    let c = d.counters;
    let mut first = format!(
        "{} · {} · {} · sichtbar {} · unterwegs {} · Außenwelt {} · Tick {}",
        d.clock,
        d.speed,
        d.cut,
        c.visible,
        c.travelling,
        c.outside,
        group_thousands(d.tick)
    );
    if c.full > 0 {
        first.push_str(&format!(" · LOD 0: {}", c.full));
    }
    let fps = (d.fps).map(|(mean, low)| format!("FPS {mean:.0}, 1-%-Tief {low:.0} (10 s)"));
    let second: Vec<_> = fps.into_iter().chain(d.stuck.map(str::to_owned)).collect();
    [first, second.join(" · ")]
}

/// Tick mit Leerzeichen als Tausendertrenner („432 610“).
pub fn group_thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// Deutscher Name eines Stockwerks.
pub fn floor_name(floor: i8) -> String {
    match floor {
        f if f < 0 => "Keller".into(),
        0 => "EG".into(),
        f => format!("{f}. OG"),
    }
}

/// Name eines Orts, im Haus mit Stockwerk: „Treppenhaus 1. OG“, „Gehweg“.
fn place_text(layout: &SceneLayout, id: PlaceId) -> String {
    let Some(name) = layout.place_name(id) else {
        return id.to_string();
    };
    let inside = layout.place(id).filter(|p| p.building.is_some());
    match inside.map(|p| floor_name(p.floor)) {
        // Der Keller heißt schon so.
        Some(floor) if floor != name => format!("{name} {floor}"),
        _ => name.to_owned(),
    }
}

/// Voller Name eines Bewohners, sonst seine Nummer.
fn full_name(sim: &SimWorld, id: AgentId) -> String {
    let world = sim.world();
    let entity = world.resource::<AgentIndex>().0.get(&id);
    entity
        .and_then(|&e| world.get::<Identity>(e))
        .map_or_else(|| id.to_string(), Identity::full_name)
}

/// Festhänger seit dem Programmstart und der letzte davon: „Festhänger 2 ·
/// zuletzt Mira Yılmaz in Bäckerei EG, Mo 07:12“. `None` ohne Festhänger.
pub fn stuck_text(stats: &NavStats, sim: &SimWorld, layout: &SceneLayout) -> Option<String> {
    let n = Some(stats.stuck()).filter(|&n| n > 0)?;
    let mut text = format!("Festhänger {}", group_thousands(n));
    if let Some(last) = stats.last_stuck {
        text.push_str(&format!(
            " · zuletzt {} in {}, {}",
            full_name(sim, last.agent),
            place_text(layout, last.place),
            clock_text(last.at)
        ));
    }
    Some(text)
}

/// Uhrzeit mit Sekunden, an einem anderen Tag als `now` mit Wochentag.
fn time_text(now: SimTime, time: SimTime) -> String {
    let text = clock_text_seconds(time);
    match text.split_once(' ') {
        Some((_, clock)) if time.day() == now.day() => clock.to_owned(),
        _ => text,
    }
}

/// Feld zu einem Bewohner, auch zu einem in der Außenwelt: Name, Rolle und
/// LOD-Stufe; Task mit ID und was er gerade tut, bis wann; unterwegs dazu der
/// nächste Ort und das Ziel. `None`, wenn es ihn nicht gibt.
pub fn agent_lines(
    sim: &SimWorld,
    registry: &Registry,
    layout: &SceneLayout,
    id: AgentId,
) -> Option<Vec<String>> {
    let world = sim.world();
    let &entity = world.resource::<AgentIndex>().0.get(&id)?;
    let name = full_name(sim, id);
    let role = world.get::<Role>(entity).map(|r| r.role_id.as_str());
    let role = role.map_or("ohne Rolle", |id| {
        registry.roles.get(id).map_or(id, |r| &r.name)
    });
    let lod = match sim.lod_level(id)? {
        LodLevel::Full => 0,
        LodLevel::Abstract => 2,
    };
    let mut lines = vec![format!("{name} · {role} · LOD {lod}")];

    let task = world.get::<CurrentTask>(entity);
    let doing = activity(
        registry,
        layout,
        task,
        world.get::<ActiveInteraction>(entity),
    );
    let Some(task) = task else {
        lines.push(doing);
        return Some(lines);
    };
    // Bei Ein-Schritt-Tasks ist die Task-ID die einer Interaktion.
    let key = &task.task_id;
    let title = (registry.tasks.get(key).map(|t| &t.name))
        .or_else(|| registry.interactions.get(key).map(|i| &i.name))
        .filter(|name| !name.is_empty())
        .unwrap_or(key);
    let end = time_text(sim.now(), task.expected_end);
    let until = match &task.phase {
        TaskPhase::Travelling { .. } => format!("unterwegs bis {end}"),
        TaskPhase::Interacting { .. } if doing == *title => format!("bis {end}"),
        TaskPhase::Interacting { .. } => format!("{doing} bis {end}"),
        // Hier endet die Geduld, nicht das Warten.
        TaskPhase::Waiting { .. }
        | TaskPhase::AwaitingPartners { .. }
        | TaskPhase::Queued { .. } => format!("{doing}, höchstens bis {end}"),
    };
    lines.push(format!("{title} ({key}) · {until}"));
    if let TaskPhase::Travelling { next, .. } = &task.phase {
        lines.push(format!(
            "nächster Ort {} · Ziel {}",
            place_text(layout, *next),
            place_text(layout, task.place)
        ));
    }
    Some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thousands_are_grouped() {
        assert_eq!(group_thousands(0), "0");
        assert_eq!(group_thousands(999), "999");
        assert_eq!(group_thousands(1_000), "1 000");
        assert_eq!(group_thousands(432_610), "432 610");
        assert_eq!(group_thousands(1_234_567), "1 234 567");
    }

    #[test]
    fn floors_and_times_are_short() {
        assert_eq!([-1, 0, 2].map(floor_name), ["Keller", "EG", "2. OG"]);
        let (now, later) = (SimTime::at(1, 23, 0), SimTime::at(2, 0, 30));
        assert_eq!(time_text(now, now), "23:00:00");
        assert_eq!(time_text(now, later), "Mi 00:30:00");
    }

    #[test]
    fn overlay_lines_wording() {
        let mut d = OverlayData {
            clock: "Di 04:52",
            speed: "5×",
            cut: "bis 2. OG",
            counters: SceneCounters {
                visible: 23,
                travelling: 3,
                outside: 7,
                full: 0,
            },
            tick: 432_610,
            fps: None,
            stuck: None,
        };
        let first = "Di 04:52 · 5× · bis 2. OG · sichtbar 23 · unterwegs 3 · Außenwelt 7 · \
                     Tick 432 610";
        assert_eq!(overlay_lines(&d), [first, ""]);
        d.counters.full = 5;
        d.fps = Some((143.4, 96.7));
        let fps = "FPS 143, 1-%-Tief 97 (10 s)";
        let first = format!("{first} · LOD 0: 5");
        assert_eq!(overlay_lines(&d), [first.as_str(), fps]);
        d.stuck = Some("Festhänger 2");
        assert_eq!(overlay_lines(&d)[1], format!("{fps} · Festhänger 2"));
        d.fps = None;
        assert_eq!(overlay_lines(&d)[1], "Festhänger 2");
    }
}
