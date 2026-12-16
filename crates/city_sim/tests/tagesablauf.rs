//! Snapshot-Tests der Tagesabläufe (Umsetzungsplan M1, Aufgabe 1.12; Issue
//! #15): ein Bäcker, ein Pendler und ein Rentner im Mini-Viertel, Seed 1,
//! zwei Spieltage. Jede Verhaltensänderung wird als Diff sichtbar.
//!
//! Aktualisieren: `cargo insta review` (oder `INSTA_UPDATE=always cargo test
//! -p city_sim --test tagesablauf`), dann den Diff im Pull Request begründen.

use city_content::Registry;
use city_core::{AgentId, SimTime};
use city_sim::scheduler::AgentIndex;
use city_sim::{
    Identity, ObjectIndex, PlaceIndex, Role, SimWorld, SmartObject, TaskEvent, TaskEventKind,
};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::PathBuf;

const SEED: u64 = 1;
const DAYS: u64 = 2;

/// Ein Task im Snapshot.
struct Line {
    start: SimTime,
    route_minutes: u64,
    end: Option<SimTime>,
    interaction: String,
    /// Ort des ersten Objekts; `None`, solange der Task keins erreicht hat
    /// (Ausgabe „?“).
    place: Option<String>,
    aborted: Option<&'static str>,
}

fn registry() -> Registry {
    Registry::load_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
}

/// Simuliert zwei Tage und gibt alle Task-Ereignisse zurück.
fn simulate(registry: &Registry) -> (SimWorld, Vec<TaskEvent>) {
    let mut sim = SimWorld::new(SEED, registry);
    sim.populate_district(registry, "mini").unwrap();
    let mut events = Vec::new();
    // Stündlich abholen, damit der Ringpuffer nie überläuft.
    for hour in 1..=DAYS * 24 {
        sim.run_until(SimTime::at(0, hour, 0), true);
        events.extend(sim.drain_task_events());
    }
    (sim, events)
}

/// Erster Bewohner (nach `AgentId`) mit der Rolle `role`.
fn first_with_role(sim: &SimWorld, role: &str) -> AgentId {
    let world = sim.world();
    world
        .resource::<AgentIndex>()
        .0
        .iter()
        .find(|&(_, &e)| world.get::<Role>(e).is_some_and(|r| r.role_id == role))
        .map(|(&id, _)| id)
        .unwrap_or_else(|| panic!("kein Bewohner mit Rolle {role}"))
}

/// Ort des Objekts eines Ereignisses (`None` ohne Objekt).
fn place_of(sim: &SimWorld, ev: &TaskEvent) -> Option<String> {
    let world = sim.world();
    let place = ev
        .object_id
        .and_then(|o| world.resource::<ObjectIndex>().0.get(&o).copied())
        .and_then(|e| world.get::<SmartObject>(e))
        .map(|o| o.place)?;
    world
        .resource::<PlaceIndex>()
        .meta(place)
        .map(|m| m.key.clone())
}

/// Bezeichnung einer Task-Zeile (Entwurf #49, 8.3): die Task-ID bei einem
/// zusammengesetzten Task aus `tasks.ron`, sonst die Interaktion des
/// ersten Schritts (bei Ein-Schritt-Tasks gleich der Task-ID).
fn label_of(registry: &Registry, ev: &TaskEvent) -> String {
    if registry.tasks.contains_key(&ev.task_id) {
        return ev.task_id.clone();
    }
    ev.interaction_id
        .clone()
        .unwrap_or_else(|| ev.task_id.clone())
}

fn clock(t: SimTime) -> String {
    format!("{:02}:{:02}", t.hour(), t.minute())
}

/// Tagesablauf eines Bewohners als lesbarer Text, eine Zeile je Task.
fn day_log(sim: &SimWorld, registry: &Registry, events: &[TaskEvent], id: AgentId) -> String {
    let world = sim.world();
    let entity = world.resource::<AgentIndex>().0[&id];
    let name = world.get::<Identity>(entity).unwrap().full_name();
    let role = &world.get::<Role>(entity).unwrap().role_id;
    let mut lines: Vec<Line> = Vec::new();
    for ev in events.iter().filter(|e| e.agent == id) {
        let open = lines.last_mut().filter(|l| l.end.is_none());
        match &ev.kind {
            TaskEventKind::Started { route_ticks } => {
                if let Some(previous) = open {
                    previous.end = Some(ev.at);
                }
                lines.push(Line {
                    start: ev.at,
                    route_minutes: route_ticks / SimTime::TICKS_PER_MINUTE,
                    end: None,
                    interaction: label_of(registry, ev),
                    place: place_of(sim, ev),
                    aborted: None,
                });
            }
            // Ohne Objekt beim Start (zusammengesetzter Task): Ort der ersten
            // Ankunft (Entwurf #49, 8.3).
            TaskEventKind::Arrived { .. } => {
                if let Some(line) = open
                    && line.place.is_none()
                {
                    line.place = place_of(sim, ev);
                }
            }
            TaskEventKind::StepStarted { .. }
            | TaskEventKind::StepFinished
            | TaskEventKind::CompensationRan { .. }
            | TaskEventKind::QueueJoined { .. }
            | TaskEventKind::QueueLeft { .. }
            | TaskEventKind::InterruptedBy { .. }
            | TaskEventKind::AwaitingPartners { .. }
            | TaskEventKind::GoodsTaken { .. }
            | TaskEventKind::GoodsPaid { .. }
            | TaskEventKind::GoodsReturned { .. } => {}
            TaskEventKind::Finished => {
                if let Some(line) = open {
                    line.end = Some(ev.at);
                }
            }
            TaskEventKind::Aborted(reason) => {
                if let Some(line) = open {
                    line.end = Some(ev.at);
                    line.aborted = Some(reason.as_str());
                }
            }
        }
    }
    let mut out = format!(
        "{name} ({}), {id}, Seed {SEED}\n",
        registry.roles[role].name
    );
    let mut day = None;
    for l in &lines {
        if day != Some(l.start.day()) {
            day = Some(l.start.day());
            let _ = writeln!(out, "\nTag {} ({:?})", l.start.day() + 1, l.start.weekday());
        }
        let end = l.end.map_or_else(|| "läuft".into(), clock);
        let mut note = String::new();
        if l.route_minutes > 0 {
            let _ = write!(note, "  Weg {} min", l.route_minutes);
        }
        if let Some(reason) = l.aborted {
            let _ = write!(note, "  ABBR. {reason}");
        }
        let _ = writeln!(
            out,
            "  {}–{:<6} {:<22} {}{note}",
            clock(l.start),
            end,
            l.interaction,
            l.place.as_deref().unwrap_or("?")
        );
    }
    out
}

/// Abnahme #15: Tagesabläufe von Bäcker, Pendler und Rentner über zwei
/// Spieltage.
#[test]
fn tagesablaeufe_drei_bewohner() {
    let registry = registry();
    let (sim, events) = simulate(&registry);
    let mut snapshots = BTreeMap::new();
    for role in ["baker", "commuter", "retiree"] {
        let id = first_with_role(&sim, role);
        snapshots.insert(role, day_log(&sim, &registry, &events, id));
    }
    for (role, log) in snapshots {
        insta::assert_snapshot!(format!("tagesablauf_{role}"), log);
    }
}
