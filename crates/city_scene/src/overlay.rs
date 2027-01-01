//! Texte der Anzeige (Werte, Bewohner im Blick) als reine Funktionen (Issue #124).

use crate::{MOVING_OUT, SceneCounters, SceneLayout, activity, clock_text, clock_text_seconds};
use city_content::Registry;
use city_core::{AgentId, PlaceId, SimTime};
use city_sim::scheduler::AgentIndex;
use city_sim::{
    ActiveInteraction, CurrentTask, Identity, LodLevel, NavStats, Role, SimWorld, TaskPhase,
};

/// Werte für die Fehlersuche. Uhr und Zeitfaktor zeigt die Ansicht selbst.
#[derive(Clone, Copy, Debug)]
pub struct ValueData<'a> {
    pub counters: SceneCounters,
    pub tick: u64,
    /// Mittel und 1-%-Tief der letzten zehn Sekunden.
    pub fps: Option<(f32, f32)>,
    /// Text aus [`stuck_text`].
    pub stuck: Option<&'a str>,
}

/// Zeilen des Wertefelds. Ohne Bildrate oder Festhänger fehlt deren Zeile.
pub fn value_lines(d: &ValueData) -> Vec<String> {
    let c = d.counters;
    let fps = (d.fps).map(|(mean, low)| format!("FPS {mean:.0} · 1-%-Tief {low:.0}"));
    let mut lines: Vec<_> = fps.into_iter().collect();
    lines.extend([
        format!("sichtbar {} · unterwegs {}", c.visible, c.travelling),
        format!("Außenwelt {} · LOD 0: {}", c.outside, c.full),
        format!("Tick {}", group_thousands(d.tick)),
    ]);
    lines.extend(d.stuck.map(str::to_owned));
    lines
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

/// Voller Name eines Bewohners oder Ausgezogenen, sonst seine Nummer.
fn full_name(sim: &SimWorld, id: AgentId) -> String {
    let world = sim.world();
    let entity = world.resource::<AgentIndex>().0.get(&id);
    let left = || sim.departures().get(id)?.identity.as_ref();
    entity
        .and_then(|&e| world.get::<Identity>(e))
        .or_else(left)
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
    agent_field(sim, registry, layout, id, true)
}

/// Dasselbe Feld, ohne `details` ohne LOD-Stufe und IDs: So steht es im Spiel.
pub fn agent_field(
    sim: &SimWorld,
    registry: &Registry,
    layout: &SceneLayout,
    id: AgentId,
    details: bool,
) -> Option<Vec<String>> {
    let lod_text = |lod: u8| match details {
        true => format!(" · LOD {lod}"),
        false => String::new(),
    };
    let world = sim.world();
    let role_name = |role: Option<&str>| {
        role.map_or("ohne Rolle".to_owned(), |id| {
            registry
                .roles
                .get(id)
                .map_or(id.to_owned(), |r| r.name.clone())
        })
    };
    if let Some(departure) = sim.departures().get(id) {
        let role = role_name(departure.role_id.as_deref());
        let lod = if sim.body(id).is_some() { 0 } else { 2 };
        let until = time_text(sim.now(), departure.until);
        let way = match departure.leg {
            Some(leg) => format!(
                "nächster Ort {} · Ziel {}",
                place_text(layout, leg.next),
                place_text(layout, leg.exit)
            ),
            None => "der Weg ist versperrt".to_owned(),
        };
        return Some(vec![
            format!("{} · {role}{}", full_name(sim, id), lod_text(lod)),
            format!("{MOVING_OUT} · spätestens fort um {until}"),
            way,
        ]);
    }
    let &entity = world.resource::<AgentIndex>().0.get(&id)?;
    // Der Spieler hat keinen Namen.
    let name = match sim.player() {
        Some(player) if player == id => "Du".to_owned(),
        _ => full_name(sim, id),
    };
    let role = role_name(world.get::<Role>(entity).map(|r| r.role_id.as_str()));
    let lod = match sim.lod_level(id)? {
        LodLevel::Full => 0,
        LodLevel::Abstract => 2,
    };
    let mut lines = vec![format!("{name} · {role}{}", lod_text(lod))];

    let task = world.get::<CurrentTask>(entity);
    let doing = activity(
        registry,
        layout,
        task,
        world.get::<ActiveInteraction>(entity),
    );
    let Some(task) = task else {
        // Zwischen zwei Tätigkeiten steht dort nur „—“.
        if details {
            lines.push(doing);
        }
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
    let key = match details {
        true => format!(" ({key})"),
        false => String::new(),
    };
    lines.push(format!("{title}{key} · {until}"));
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
    fn value_lines_wording() {
        let mut d = ValueData {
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
        let counters = ["sichtbar 23 · unterwegs 3", "Außenwelt 7 · LOD 0: 0"];
        let tick = "Tick 432 610";
        assert_eq!(value_lines(&d), [counters[0], counters[1], tick]);
        d.counters.full = 5;
        d.fps = Some((143.4, 96.7));
        d.stuck = Some("Festhänger 2");
        let want = [
            "FPS 143 · 1-%-Tief 97",
            counters[0],
            "Außenwelt 7 · LOD 0: 5",
            tick,
            "Festhänger 2",
        ];
        assert_eq!(value_lines(&d), want);
    }
}
