//! Darstellungsmodell in LOD 2 (Aufgabe 3.3, Entwurf M3 §1.4, #118).
//!
//! Aus `&SimWorld`, `&Registry` und der Darstellungszeit `t` entsteht für
//! jeden sichtbaren Agenten eine Kapsel: Position, Blickrichtung, Stockwerk,
//! Rollenfarbe und Beschriftung („Lena · Duschen“, „Tom · unterwegs →
//! Backstube“). Dazu kommen der Uhrtext und die Zähler „Außenwelt“ und
//! „unterwegs“. Für animierte Figuren (Issue #210) nennt die Szene Geschlecht,
//! Tätigkeit samt Zeiten und zurückgelegten Weg; welche Figur jemand bekommt,
//! steht in [`figure()`]. Kapseln brauchen davon nichts.
//!
//! - **Rein und ohne Zustand.** Gelesen wird wie im Monitor über
//!   `AgentIndex` und `world.get` (`Location`, `CurrentTask`,
//!   `ActiveInteraction`, `Identity`, `Role`); geschrieben wird nichts.
//! - **Geometrie aus `city_nav::motion`.** Standpunkt je (Agent, Ort), nie
//!   auf einer Treppe, und Kantenweg Standpunkt → Portalpunkt → Standpunkt;
//!   dieselben Formeln nutzt ab 3.5 die Simulation beim Aufstufen.
//! - **Am Slot.** Wer etwas tut oder ansteht, steht, sitzt oder liegt auch in
//!   LOD 2 an seinem Slot, mit dessen Blick (`SimWorld::resting_body`). Am
//!   Standpunkt sind nur Untätige, und alle, solange die Simulation keine
//!   Navigation hat. Ein Weg beginnt und endet am Standpunkt; die Kapsel springt
//!   deshalb bei Ankunft und Aufbruch. `city_view` glättet das.
//! - **Unsichtbar** sind Agenten an abstrakten Orten (Außenwelt) und auf
//!   Tram-Kanten; sie zählen in [`SceneCounters::outside`].
//! - **Ausgezogene** (Issue #206) sind keine Agenten mehr, stehen aber mit ihrem Koffer in
//!   der Szene, bis sie die Tram erreichen ([`AgentVisual::luggage`]).
//! - **In LOD 0** (Issue #119) kommen Lage, Blick, Haltung und Stockwerk aus
//!   dem [`Body`] des Agenten statt aus den Formeln von LOD 2; dafür braucht
//!   das Layout die Nav-Geometrie der Simulation ([`SceneLayout::with_nav`]).
//!   Wer an keinem Slot steht, blickt auch dort wie in LOD 2; wer vor einer
//!   verschlossenen Tür steht (Issue #158), blickt auf sie.
//!   Tätigkeit, Zähler und Unsichtbarkeit folgen weiter der Simulation.
//!
//! Ohne Bevy (Abhängigkeitsregel, `scripts/check-sim-deps.sh`).
//!
//! ## Zeit
//!
//! `t` ist die Darstellungszeit in Ticks als Kommazahl. Der Zustand mit
//! `sim.now() = N` enthält die Ergebnisse der Ticks bis `N − 1`: Eine Kante,
//! die im Tick `L` beginnt, hat `leg_arrival = L + c`, steht aber erst ab
//! `now = L + 1` im Zustand. Damit die Kapsel dort bei Anteil 0 beginnt und
//! an jedem Kantenwechsel stetig weiterläuft, gilt `t ∈ [N − 1, N)`; die
//! Brücke übergibt [`scene_time`]`(now, frac)` mit dem Takt-Rest `frac`. Für
//! den Weg eines Körpers gilt dasselbe: Er beginnt im Tick `depart` und steht
//! ab `now = depart + 1` im Zustand.

pub mod light;

mod beside;
mod body;
mod figure;
mod layout;
mod overlay;
mod path;

pub use figure::{FIGURES_FEMALE, FIGURES_MALE, figure};
pub use layout::{Posture, SceneEdge, SceneLayout, ScenePlace, ScenePortal, place_name};
pub use overlay::{
    ValueData, agent_field, agent_lines, floor_name, group_thousands, stuck_text, value_lines,
};
pub use path::{PathAhead, path_ahead};

use city_content::{Gender, Registry};
use city_core::{AgentId, PlaceId, SimTime, Vec3, Weekday};
use city_nav::EdgeKind;
use city_nav::motion::{floor_y, leg_fraction, point_on_leg};
use city_sim::climate::SLEEP_TAG;
use city_sim::scheduler::AgentIndex;
use city_sim::{
    ActiveInteraction, Body, CurrentTask, Departure, Identity, Location, Role, SimWorld,
    SmartObject, TaskPhase,
};
use std::collections::BTreeMap;

/// Rollenfarbe einer Kapsel (sRGB, 8 Bit je Kanal).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoleColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RoleColor {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

/// Farbe nach Rolle (Bäcker, Verkäufer, Pendler, Rentner, Handwerker,
/// arbeitslos, Flaschensammler; ohne oder mit unbekannter Rolle grau). Reine
/// Darstellung, deshalb im Code und nicht im Content.
pub fn role_color(role_id: Option<&str>) -> RoleColor {
    match role_id {
        Some("baker") => RoleColor::new(0xE0, 0x8A, 0x1E),
        Some("shopkeeper") => RoleColor::new(0x2A, 0xA1, 0x98),
        Some("commuter") => RoleColor::new(0x3B, 0x6E, 0xD8),
        Some("retiree") => RoleColor::new(0x9B, 0x59, 0xB6),
        Some("craftsman") => RoleColor::new(0x8D, 0x5A, 0x2B),
        Some("unemployed") => RoleColor::new(0xC0, 0x39, 0x2B),
        Some("bottle_collector") => RoleColor::new(0x5F, 0x8A, 0x1E),
        _ => RoleColor::new(0x9E, 0x9E, 0x9E),
    }
}

/// Was die Kapsel gerade tut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VisualState {
    /// Ohne Task.
    Idle,
    Interacting,
    /// `Wait`-Schritt oder Warten auf Mitspieler.
    Waiting,
    /// In einer Warteschlange.
    Queued,
    /// Unterwegs auf der Kante `Location → next`, Anteil `fraction`.
    Travelling {
        next: PlaceId,
        kind: EdgeKind,
        fraction: f32,
    },
}

/// Laufende Interaktion, wie eine Animation sie braucht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisualAction {
    /// Animations-Tag des Akteurs aus dem Content („sit_relax“). Bei mehreren
    /// Akteuren der des eigenen Slots: An der Theke kauft der eine und
    /// bedient der andere.
    pub tag: String,
    /// Typ des Objekts; `None` bei einem losen oder getragenen Gegenstand.
    pub object_type: Option<String>,
    /// Slot am Objekt; leer bei einem Gegenstand.
    pub slot: String,
    pub started_at: SimTime,
    /// Geplantes Ende. Ein Abbruch kann früher kommen.
    pub ends_at: SimTime,
}

/// Das feste Stück zwischen einem Slot und dem Netz, auf dem ein Körper in LOD 0 gerade
/// geht. Liegt der Slot auf einem Möbel, führt es durch das Möbel.
#[derive(Clone, Debug, PartialEq)]
pub enum SlotStep {
    /// Zum Slot am Punkt `slot`, um dort zu tun, was das Animations-Tag `tag` nennt. Die
    /// Interaktion kann schon laufen.
    Arriving { slot: Vec3, tag: String },
    /// Von einem Slot weg.
    Leaving,
}

/// Beschriftung eines Ausgezogenen auf dem Weg zur Tram.
pub(crate) const MOVING_OUT: &str = "zieht aus";

/// Eine sichtbare Kapsel.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentVisual {
    pub agent: AgentId,
    /// Fußpunkt in Weltkoordinaten (Meter).
    pub position: Vec3,
    /// Blickrichtung in Grad wie `Intent::PlayerPose`: 0° = Blick entlang
    /// −Z (Norden), positiv gegen den Uhrzeigersinn von oben; `[0°, 360°)`.
    pub yaw: f32,
    /// Haltung; nur an einem Slot anders als [`Posture::Standing`].
    pub posture: Posture,
    /// Stockwerk für den Stockwerk-Schnitt. Auf Treppen das Höhenband der
    /// Position, sonst das Stockwerk des Orts, auf dessen Stück die Kapsel
    /// gerade läuft. In LOD 0 das Stockwerk der Kachel des Körpers.
    pub floor: i8,
    /// Gebäude wie bei `floor`; `None` auf Außenzonen.
    pub building: Option<String>,
    /// Aktueller Ort (`Location`).
    pub place: PlaceId,
    /// Ort, zu dem er unterwegs ist: das Ende des Wegs, nicht der nächste Raum.
    pub bound_for: Option<PlaceId>,
    pub color: RoleColor,
    /// „Vorname · Tätigkeit“ ([`display_name`]: „Peter S.“, wenn zwei
    /// Bewohner Peter heißen).
    pub label: String,
    pub state: VisualState,
    /// Schläft: führt gerade eine Interaktion mit dem Tag `sleep` aus. Die
    /// Haltung taugt dafür nicht, ohne Navigation liegt niemand.
    pub asleep: bool,
    /// Für die Wahl der [`figure()`]; `None` ohne [`Identity`].
    pub gender: Option<Gender>,
    /// Was er gerade an Ort und Stelle tut. `None`, solange er geht: In LOD 0
    /// kann der Körper noch auf dem Weg zum Slot sein, wenn die Interaktion
    /// schon läuft. Beschriftung und `state` nennen sie dann bereits.
    pub action: Option<VisualAction>,
    /// Waagerecht gegangene Strecke (Meter) auf der laufenden Kante, in LOD 0
    /// auf dem laufenden Weg des Körpers; beginnt auf jedem Weg bei 0. `None`,
    /// wer steht, auch unterwegs vor einer verschlossenen Tür.
    pub walked: Option<f32>,
    /// Kommt er in LOD 0 gerade am Slot an, oder verlässt er ihn? In LOD 2 gibt es dieses
    /// Stück nicht.
    pub slot_step: Option<SlotStep>,
    /// Trägt er einen Koffer? Nur wer ausgezogen und auf dem Weg zur Tram ist (Issue #206).
    pub luggage: bool,
}

/// Zähler für das Wertefeld.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SceneCounters {
    /// Sichtbare Kapseln.
    pub visible: usize,
    /// Davon unterwegs.
    pub travelling: usize,
    /// Unsichtbar: an abstrakten Orten oder auf einer Tram-Kante.
    pub outside: usize,
    /// Sichtbare mit Körper, also in LOD 0.
    pub full: usize,
}

/// Alles, was die Darstellung zu einem Zeitpunkt braucht.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    /// Sichtbare Kapseln, nach `AgentId` sortiert.
    pub agents: Vec<AgentVisual>,
    pub counters: SceneCounters,
    /// Uhr mit Wochentag, z. B. „Di 04:52“.
    pub clock: String,
}

/// Darstellungszeit zum Zustand mit `now` und dem Takt-Rest `frac ∈ [0, 1)`
/// (siehe „Zeit“ in der Crate-Doku): `now − 1 + frac`.
pub fn scene_time(now: SimTime, frac: f64) -> f64 {
    now.ticks() as f64 - 1.0 + frac
}

/// Kurzname des Wochentags.
pub const fn weekday_short(day: Weekday) -> &'static str {
    match day {
        Weekday::Monday => "Mo",
        Weekday::Tuesday => "Di",
        Weekday::Wednesday => "Mi",
        Weekday::Thursday => "Do",
        Weekday::Friday => "Fr",
        Weekday::Saturday => "Sa",
        Weekday::Sunday => "So",
    }
}

/// Uhrtext mit Wochentag: „Di 04:52“.
pub fn clock_text(time: SimTime) -> String {
    format!(
        "{} {:02}:{:02}",
        weekday_short(time.weekday()),
        time.hour(),
        time.minute()
    )
}

/// Uhrtext mit Sekunden für Aufnahmen: „Di 04:47:05“ (halbe Sekunden
/// abgeschnitten).
pub fn clock_text_seconds(time: SimTime) -> String {
    let seconds = (time.ticks() % SimTime::TICKS_PER_MINUTE) / SimTime::TICKS_PER_SECOND;
    format!("{}:{seconds:02}", clock_text(time))
}

/// Blickrichtung eines waagerechten Vektors in Grad (Konvention von
/// [`AgentVisual::yaw`]); `None` beim Nullvektor. Winkelfunktionen nur hier
/// in der Darstellung, nicht in `city_nav::motion`.
pub fn yaw_of(direction: Vec3) -> Option<f32> {
    if direction.x == 0.0 && direction.z == 0.0 {
        return None;
    }
    let deg = (-direction.x).atan2(-direction.z).to_degrees();
    // `rem_euclid` kann für einen winzigen negativen Winkel auf 360,0
    // runden.
    let deg = deg.rem_euclid(360.0);
    Some(if deg >= 360.0 { 0.0 } else { deg })
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x - b.x, a.y - b.y, a.z - b.z)
}

/// Stockwerk des Höhenbands, in dem `y` liegt (1 mm Toleranz nach unten
/// wie `city_graybox::coords::world_to_plan`).
fn floor_of_height(y: f32) -> i8 {
    let h = f64::from(floor_y(1));
    ((f64::from(y) + 0.001) / h).floor() as i8
}

/// Name für die Beschriftung: der Vorname, bei mehrfach vergebenem Vornamen
/// mit dem Anfangsbuchstaben des Nachnamens („Peter S.“).
pub fn display_name(identity: &Identity, ambiguous: bool) -> String {
    match identity.last_name.chars().next() {
        Some(initial) if ambiguous => format!("{} {initial}.", identity.first_name),
        _ => identity.first_name.clone(),
    }
}

/// Tätigkeit für die Beschriftung.
fn activity(
    registry: &Registry,
    layout: &SceneLayout,
    task: Option<&CurrentTask>,
    interaction: Option<&ActiveInteraction>,
) -> String {
    let interaction_name = |id: &str| {
        registry
            .interactions
            .get(id)
            .map(|i| i.name.as_str())
            .filter(|n| !n.is_empty())
            .unwrap_or(id)
            .to_owned()
    };
    let Some(task) = task else {
        return match interaction {
            Some(a) => interaction_name(&a.interaction_id),
            None => "—".to_owned(),
        };
    };
    match &task.phase {
        TaskPhase::Travelling { .. } => {
            let target = layout
                .place_name(task.place)
                .map_or_else(|| task.place.to_string(), str::to_owned);
            format!("unterwegs → {target}")
        }
        TaskPhase::Interacting { .. } => match interaction
            .map(|a| a.interaction_id.as_str())
            .or_else(|| task.interaction_id())
        {
            Some(id) => interaction_name(id),
            None => task.task_id.clone(),
        },
        TaskPhase::Queued { .. } => "wartet in der Schlange".to_owned(),
        TaskPhase::Waiting { .. } | TaskPhase::AwaitingPartners { .. } => "wartet".to_owned(),
    }
}

/// Animations-Tag des Akteurs am Slot `slot`.
fn animation<'a>(registry: &'a Registry, interaction: &str, slot: &str) -> Option<&'a str> {
    let mut actors = registry.interactions.get(interaction)?.actors.iter();
    let actor = actors.find(|a| a.slots().any(|s| s == slot))?;
    Some(&actor.animation)
}

/// Was der Körper am Ende seines Wegs tut: die laufende Interaktion, sonst das Ziel der
/// Reise.
fn slot_step(
    registry: &Registry,
    end: body::Piece,
    task: Option<&CurrentTask>,
    interaction: Option<&ActiveInteraction>,
) -> Option<SlotStep> {
    let slot = match end {
        body::Piece::Leaving => return Some(SlotStep::Leaving),
        body::Piece::Arriving(slot) => slot,
    };
    let (id, at) = match interaction {
        Some(a) => (a.interaction_id.as_str(), a.slot.as_str()),
        // Wer zu einem Warteplatz geht, hat noch kein Ziel.
        None => (task?.interaction_id()?, task?.slot()?),
    };
    let tag = animation(registry, id, at)?.to_owned();
    Some(SlotStep::Arriving { slot, tag })
}

/// Die laufende Interaktion `active` für die Darstellung; `None`, wenn der
/// Content sie nicht mehr kennt.
fn visual_action(
    sim: &SimWorld,
    registry: &Registry,
    active: &ActiveInteraction,
) -> Option<VisualAction> {
    let tag = animation(registry, &active.interaction_id, &active.slot)?;
    let object = (active.object())
        .and_then(|_| sim.world().get::<SmartObject>(active.object_entity))
        .map(|o| o.type_id.clone());
    Some(VisualAction {
        tag: tag.to_owned(),
        object_type: object,
        slot: active.slot.clone(),
        started_at: active.started_at,
        ends_at: active.ends_at,
    })
}

/// Wer steht, blickt vom Standpunkt zur Mitte des Orts.
fn at_standpoint(layout: &SceneLayout, agent: AgentId, here: &ScenePlace) -> (Vec3, f32) {
    let position = (layout.standpoint(agent, here.place)).unwrap_or_else(|| here.rect.center());
    let yaw = yaw_of(sub(here.rect.center(), position)).unwrap_or(0.0);
    (position, yaw)
}

/// Kapsel auf einer Kante, wie LOD 2 sie zeigt.
struct OnEdge {
    position: Vec3,
    yaw: f32,
    floor: i8,
    building: Option<String>,
    state: VisualState,
    walked: Option<f32>,
}

/// Wer von `place` (in `here`) nach `next` geht und um `leg_arrival` ankommt. `None` auf dem
/// Weg in die Außenwelt und in der Tram.
fn on_edge(
    layout: &SceneLayout,
    agent: AgentId,
    (place, next): (PlaceId, PlaceId),
    leg_arrival: SimTime,
    here: &ScenePlace,
    t: f64,
) -> Option<OnEdge> {
    let edge = layout.edge(place, next);
    let (there, leg) = (layout.place(next)?, layout.leg(agent, place, next)?);
    if edge.is_some_and(|e| e.kind == EdgeKind::Tram) {
        return None;
    }
    let cost = edge.map_or(1, |e| e.cost_ticks);
    let fraction = leg_fraction(t, leg_arrival.ticks(), cost);
    let lp = point_on_leg(&leg, fraction);
    let length = leg.lengths[0] + leg.lengths[1];
    let yaw = yaw_of(lp.direction)
        .or_else(|| yaw_of(sub(leg.points[2], leg.points[0])))
        .unwrap_or(0.0);
    let on = if lp.segment == 0 { here } else { there };
    let floor = if leg.kind == EdgeKind::Stairs {
        floor_of_height(lp.position.y)
    } else {
        on.floor
    };
    Some(OnEdge {
        position: lp.position,
        yaw,
        floor,
        building: on.building.clone(),
        state: VisualState::Travelling {
            next,
            kind: leg.kind,
            fraction,
        },
        walked: (length > 0.0).then_some(fraction * length),
    })
}

/// Ein Ausgezogener mit Koffer auf dem Weg zur Tram (Issue #206), in LOD 0 dort, wo sein
/// Körper ist. `None`, wenn er nicht zu sehen ist.
fn departing(
    layout: &SceneLayout,
    agent: AgentId,
    departure: &Departure,
    body: Option<&Body>,
    ambiguous: impl Fn(&str) -> bool,
    t: f64,
) -> Option<AgentVisual> {
    let place = departure.place;
    let here = layout.place(place)?;
    let shown = match departure.leg {
        Some(leg) => on_edge(layout, agent, (place, leg.next), leg.arrival, here, t)?,
        None => {
            let (position, yaw) = at_standpoint(layout, agent, here);
            OnEdge {
                position,
                yaw,
                floor: here.floor,
                building: here.building.clone(),
                state: VisualState::Waiting,
                walked: None,
            }
        }
    };
    let OnEdge {
        mut position,
        mut yaw,
        mut floor,
        mut building,
        state,
        mut walked,
    } = shown;
    let mut posture = Posture::Standing;
    let mut slot_step = None;
    if let Some(body) = body {
        let tile = body.tile.and_then(|tile| layout.place_of_tile(tile));
        let on = tile.and_then(|place| layout.place(place)).unwrap_or(here);
        let pose = body::pose(body, layout, at_standpoint(layout, agent, on).1, t);
        (position, yaw, posture) = (pose.position, pose.yaw, pose.posture);
        (floor, building, walked) = (on.floor, on.building.clone(), pose.walked);
        // Einen Slot, zu dem er ginge, gibt es nicht mehr.
        slot_step = (pose.piece == Some(body::Piece::Leaving)).then_some(SlotStep::Leaving);
    }
    let identity = departure.identity.as_ref();
    let name = identity.map_or_else(
        || agent.to_string(),
        |i| display_name(i, ambiguous(&i.first_name)),
    );
    Some(AgentVisual {
        agent,
        position,
        yaw,
        posture,
        floor,
        building,
        place,
        bound_for: departure.leg.map(|leg| leg.exit),
        color: role_color(departure.role_id.as_deref()),
        label: format!("{name} · {MOVING_OUT}"),
        state,
        asleep: false,
        gender: identity.map(|i| i.gender),
        action: None,
        walked,
        slot_step,
        luggage: true,
    })
}

/// Szene zur Darstellungszeit `t` (Ticks, siehe [`scene_time`]) für das
/// Viertel `district`. Liest nur; Agenten außerhalb des Viertels fehlen und
/// zählen nicht.
pub fn scene(
    sim: &SimWorld,
    registry: &Registry,
    district: &str,
    layout: &SceneLayout,
    t: f64,
) -> Scene {
    debug_assert_eq!(
        layout.district, district,
        "SceneLayout gehört zu einem anderen Viertel"
    );
    let world = sim.world();
    let index = &world.resource::<AgentIndex>().0;
    let mut agents = Vec::new();
    let mut counters = SceneCounters::default();
    // Vornamen, die mehrfach vorkommen, bekommen den Anfangsbuchstaben des
    // Nachnamens dazu („Peter S.“).
    let mut first_names: BTreeMap<&str, u32> = BTreeMap::new();
    for &entity in index.values() {
        if let Some(id) = world.get::<Identity>(entity) {
            *first_names.entry(id.first_name.as_str()).or_default() += 1;
        }
    }
    let leaving = sim.departures().iter();
    for id in leaving.filter_map(|(_, d)| d.identity.as_ref()) {
        *first_names.entry(id.first_name.as_str()).or_default() += 1;
    }
    for (&agent, &entity) in index {
        let Some(place) = world.get::<Location>(entity).map(|l| l.place) else {
            continue;
        };
        let body = world.get::<Body>(entity);
        // Ein Körper kann eine Kachel hinter `Location` liegen; gezeigt wird
        // er dort, wo er ist. Ohne Kachel (Außenwelt) gilt `Location`.
        let shown_in = body
            .and_then(|b| layout.place_of_tile(b.tile?))
            .unwrap_or(place);
        if !layout.contains(shown_in) {
            continue;
        }
        let Some(here) = layout.place(shown_in) else {
            counters.outside += 1;
            continue;
        };
        let task = world.get::<CurrentTask>(entity);
        let interaction = world.get::<ActiveInteraction>(entity);

        let rest = || at_standpoint(layout, agent, here);
        let at_rest = |state| {
            let (position, yaw) = rest();
            (position, yaw, here.floor, here.building.clone(), state)
        };
        let (mut walked, mut piece) = (None, None);
        let (mut position, mut yaw, mut floor, mut building, state) = match task.map(|t| &t.phase) {
            Some(TaskPhase::Travelling {
                next, leg_arrival, ..
            }) => {
                let Some(leg) = on_edge(layout, agent, (place, *next), *leg_arrival, here, t)
                else {
                    counters.outside += 1;
                    continue;
                };
                walked = leg.walked;
                (leg.position, leg.yaw, leg.floor, leg.building, leg.state)
            }
            Some(TaskPhase::Interacting { .. }) => at_rest(VisualState::Interacting),
            Some(TaskPhase::Waiting { .. } | TaskPhase::AwaitingPartners { .. }) => {
                at_rest(VisualState::Waiting)
            }
            Some(TaskPhase::Queued { .. }) => at_rest(VisualState::Queued),
            None => at_rest(VisualState::Idle),
        };
        let mut posture = Posture::Standing;
        counters.full += usize::from(body.is_some());
        // Wer in LOD 2 etwas tut oder ansteht, ist am selben Slot, an dem ihn
        // LOD 0 zeigt.
        let resting = match body {
            Some(_) => None,
            None => sim.resting_body(agent),
        };
        if let Some(body) = body.or(resting.as_ref()) {
            let pose = body::pose(body, layout, rest().1, t);
            (position, yaw, posture) = (pose.position, pose.yaw, pose.posture);
            (floor, building) = (here.floor, here.building.clone());
            (walked, piece) = (pose.walked, pose.piece);
            // Wer vor einer verschlossenen Tür steht, sieht sie an.
            if let VisualState::Travelling { next, .. } = state
                && body.leg.is_none()
                && shown_in == place
                && let Some(door) = layout.door(place, next)
            {
                yaw = yaw_of(sub(door, position)).unwrap_or(yaw);
            }
        }
        if matches!(state, VisualState::Travelling { .. }) {
            counters.travelling += 1;
        }
        let identity = world.get::<Identity>(entity);
        let name = identity.map_or_else(
            || agent.to_string(),
            |i| display_name(i, first_names.get(i.first_name.as_str()) > Some(&1)),
        );
        let label = format!("{name} · {}", activity(registry, layout, task, interaction));
        let travelling = matches!(state, VisualState::Travelling { .. });
        let action = interaction
            .filter(|_| !travelling && walked.is_none())
            .and_then(|a| visual_action(sim, registry, a));
        agents.push(AgentVisual {
            agent,
            position,
            yaw,
            posture,
            floor,
            building,
            place,
            bound_for: task.filter(|_| travelling).map(|t| t.place),
            color: role_color(world.get::<Role>(entity).map(|r| r.role_id.as_str())),
            label,
            state,
            asleep: interaction
                .and_then(|a| registry.interactions.get(&a.interaction_id))
                .is_some_and(|i| i.tags.iter().any(|t| t == SLEEP_TAG)),
            gender: identity.map(|i| i.gender),
            action,
            walked,
            slot_step: piece.and_then(|p| slot_step(registry, p, task, interaction)),
            luggage: false,
        });
    }
    for (agent, departure) in sim.departures().iter() {
        if !layout.contains(departure.place) {
            continue;
        }
        let ambiguous = |name: &str| first_names.get(name) > Some(&1);
        let Some(visual) = departing(layout, agent, departure, sim.body(agent), ambiguous, t)
        else {
            counters.outside += 1;
            continue;
        };
        counters.full += usize::from(sim.body(agent).is_some());
        let travelling = matches!(visual.state, VisualState::Travelling { .. });
        counters.travelling += usize::from(travelling);
        agents.push(visual);
    }
    agents.sort_by_key(|v| v.agent);
    counters.visible = agents.len();
    Scene {
        agents,
        counters,
        clock: clock_text(sim.now()),
    }
}

/// Sichtbare Kapseln zur Darstellungszeit `t`, nach `AgentId` sortiert
/// (Kurzform von [`scene`]).
pub fn agent_visuals(
    sim: &SimWorld,
    registry: &Registry,
    district: &str,
    layout: &SceneLayout,
    t: f64,
) -> Vec<AgentVisual> {
    scene(sim, registry, district, layout, t).agents
}

#[cfg(test)]
mod tests {
    use super::*;
    use city_sim::ObjectIndex;

    #[test]
    fn yaw_convention() {
        assert_eq!(yaw_of(Vec3::new(0.0, 0.0, -1.0)), Some(0.0)); // Norden
        assert_eq!(yaw_of(Vec3::new(-1.0, 0.0, 0.0)), Some(90.0)); // Westen
        assert_eq!(yaw_of(Vec3::new(0.0, 0.0, 1.0)), Some(180.0)); // Süden
        assert_eq!(yaw_of(Vec3::new(1.0, 0.0, 0.0)), Some(270.0)); // Osten
        assert_eq!(yaw_of(Vec3::new(0.0, 5.0, 0.0)), None);
        // Knapp östlich von Norden: knapp unter 360°, nie 360° selbst.
        let yaw = yaw_of(Vec3::new(1e-9, 0.0, -1.0)).unwrap();
        assert!((0.0..360.0).contains(&yaw), "{yaw}");
    }

    /// Beim Pfandsammeln steht der zweite Sammler auf dem Ausweich-Slot `b`
    /// (`or_slots`) und tut dasselbe wie der erste. An einem fremden Slot gibt es
    /// keinen Akteur.
    #[test]
    fn fallback_slots_have_an_action() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content");
        let registry = Registry::load_dir(dir).unwrap();
        let mut sim = SimWorld::new(1, &registry);
        sim.populate_district(&registry, "mini").unwrap();
        let world = sim.world();
        let area = (world.resource::<ObjectIndex>().0.iter())
            .map(|(&id, &entity)| (id, entity, world.get::<SmartObject>(entity).unwrap()))
            .find(|(_, _, o)| {
                let offered = &registry.objects[&o.type_id].interactions;
                offered.iter().any(|i| i == "area.collect_deposit")
            });
        let (object_id, object_entity, area) = area.unwrap();
        let action = |slot: &str| {
            let active = ActiveInteraction {
                object_id,
                object_entity,
                interaction_id: "area.collect_deposit".into(),
                slot: slot.into(),
                item: None,
                started_at: SimTime::from_ticks(10),
                ends_at: SimTime::from_ticks(130),
                quality: None,
            };
            visual_action(&sim, &registry, &active)
        };
        for slot in ["a", "b"] {
            let expected = VisualAction {
                tag: "search_ground".into(),
                object_type: Some(area.type_id.clone()),
                slot: slot.into(),
                started_at: SimTime::from_ticks(10),
                ends_at: SimTime::from_ticks(130),
            };
            assert_eq!(action(slot), Some(expected));
        }
        assert_eq!(action("c"), None);
    }

    #[test]
    fn clock_shows_weekday() {
        // Tag-Index 1 ist ein Dienstag (`--day 2` im Monitor).
        assert_eq!(clock_text(SimTime::at(1, 4, 52)), "Di 04:52");
        assert_eq!(clock_text(SimTime::at(0, 0, 0)), "Mo 00:00");
        assert_eq!(clock_text(SimTime::at(6, 23, 59)), "So 23:59");
        let t = SimTime::from_ticks(SimTime::at(1, 4, 47).ticks() + 11);
        assert_eq!(clock_text_seconds(t), "Di 04:47:05");
        assert_eq!(clock_text_seconds(SimTime::at(1, 4, 47)), "Di 04:47:00");
    }

    #[test]
    fn scene_time_lags_state_by_one_tick() {
        assert_eq!(scene_time(SimTime::from_ticks(100), 0.0), 99.0);
        assert_eq!(scene_time(SimTime::from_ticks(100), 0.25), 99.25);
    }

    #[test]
    fn splitmix64_copy_matches_simulation() {
        for x in [0, 1, 2, 0x9E37_79B9_7F4A_7C15, u64::MAX, 1 << 40 | 17] {
            assert_eq!(
                city_nav::motion::splitmix64(x),
                city_sim::determinism::splitmix64(x)
            );
        }
    }

    #[test]
    fn every_role_has_its_own_color() {
        let roles = [
            "baker",
            "shopkeeper",
            "commuter",
            "retiree",
            "craftsman",
            "unemployed",
            "bottle_collector",
        ];
        let mut colors: Vec<_> = roles.iter().map(|r| role_color(Some(r))).collect();
        colors.push(role_color(None));
        let n = colors.len();
        colors.sort_by_key(|c| (c.r, c.g, c.b));
        colors.dedup();
        assert_eq!(colors.len(), n);
    }
}
