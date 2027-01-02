//! Bewegung in LOD 0 (Issue #119, Notiz 0037): Abnahmetests auf `mini` mit
//! der Raster-Navigation und den echten Wegkosten.
//!
//! Der Beobachter [`Walk`] geht Tick für Tick mit den Körpern mit und prüft in
//! jedem Tick jeden Körper: kein Sprung, jeder Punkt auf dem Netz oder auf
//! einem festen Stück (Treppe oben, Slot-Endstück), Dauer und Ankunft jedes
//! Wegs. Klemme und Fortschritt rechnet er selbst nach, statt die Funktionen
//! der Simulation zu fragen.
//!
//! Nach `step()` steht ein Körper dort, wo er zum eben gerechneten Tick `t`
//! ist (nicht `t + 1`).
//!
//! Läufe mit allen Bewohnern über mehrere Tage sind mit `debug_assertions`
//! ignoriert; CI führt sie im Release aus:
//!   cargo test --release -p city_headless --test lod0
//!
//! Messwerte (Tabellen) stehen mit `-- --nocapture` auf stdout, die
//! Tempo-Tabelle je Kante in `CARGO_TARGET_TMPDIR/lod0_tempo.csv`. Den
//! Startwert der drei Tage mit allen Bewohnern ändert `LOD0_SEED=42`.

use city_content::{AccessContext, Registry};
use city_core::geom::{mm_to_world, world_to_mm};
use city_core::{AgentId, Intent, ObjectId, PlaceId, SimTime, TimeScale};
use city_graybox::BoxKind;
use city_graybox::colliders::stair_ramps;
use city_graybox::stairs::Stair;
use city_nav::geometry::{NavGeometry, NavSlot, side_points, standpoint_mm};
use city_nav::motion::point_on_leg;
use city_nav::{EdgeKind, NavBackend, NavMeshData, TileId};
use city_nav_grid::{GridBackend, GridView};
use city_scene::SceneLayout;
use city_sim::scheduler::AgentIndex;
use city_sim::{
    ActiveInteraction, CurrentTask, Identity, LegEnd, LegPath, Location, LodError, NavStats,
    PlaceIndex, Queues, Role, SimWorld, TaskPhase, object_id,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// Viertel und Startwert aller Läufe (wie `city_headless` ohne Optionen).
const DISTRICT: &str = "mini";
const SEED: u64 = 1;
/// Peter Schwarz, der Bäcker aus `a_flat_5`.
const BAKER: &str = "Peter Schwarz";
/// Größter Schritt je Tick (3,75 m/s bei 1×).
const MAX_STEP_MM: f64 = 125.0;
/// Längste Gerade zurück aufs Netz nach einem Abbruch neben dem Netz.
const MAX_BACK_MM: f64 = 500.0;
/// Dasselbe auf dem festen Stück der Treppe: Es ist 1,15 m lang, und zurück geht
/// es bis zu seinem Anfang (auf `mini` gerechnet höchstens 1,02 m).
const MAX_BACK_ON_STAIRS_MM: f64 = 1_050.0;
/// Dasselbe auf dem geraden Endstück zu einem Slot (auf `mini` gerechnet höchstens
/// 1,14 m, an der Haltestelle).
const MAX_BACK_FROM_SLOT_MM: f64 = 1_150.0;
/// Größter erlaubter Verzug eines Körpers hinter der Simulation (ohne Störung).
const MAX_LAG_TICKS: u64 = 24;
/// Dasselbe, wenn Körper mitten auf einer Kante entstehen: Dann reicht der Rest
/// der Zeit oft nicht für den Weg um die Möbel. Aus Messungen (größter Wert 56,
/// `wechsel_am_morgen` in `city_scene`), keine Regel.
const MAX_LAG_EN_ROUTE_TICKS: u64 = 64;
/// So viele Ticks darf ein Untätiger am Slot stehen: Die Aktionswahl nach dem
/// Ende eines Tasks läuft erst im nächsten Tick und bei einem Fehlstart noch
/// einmal im übernächsten.
const MAX_IDLE_AT_SLOT: u64 = 2;
/// Näher als so kommen zwei Körper einander zu nah (nur Messung).
const NEAR_MM: f64 = 300.0;
/// Abstand, den ruhende Untätige zu jedem halten, und wie weit sie dafür neben
/// ihren Standpunkt treten.
const REST_GAP_MM: f64 = 600.0;
const REST_RADIUS_MM: f64 = 1_000.0;
/// So lange dürfen zwei näher beieinander stehen: bis zur nächsten Prüfung.
const MAX_CLOSE_TICKS: u64 = 48;
/// So lange darf jemand nach einem Abbruch auf der Kante untätig dort stehen: bis
/// zur nächsten Prüfung (1,6 s bei 1×; ungestört gemessen 1 Tick).
const MAX_STRANDED_TICKS: u64 = 48;
/// Größte Höhenabweichung eines Körpers vom Boden bzw. von der Rampe (0036).
const MAX_HEIGHT_MM: i32 = 80;

/// Viertel mit Nav-Geometrie und eigenen Netzen zum Nachprüfen.
struct City {
    registry: Registry,
    geo: NavGeometry,
    /// Linien, auf denen die Ansicht Reisende in LOD 2 zeigt.
    scene: SceneLayout,
    stairs: Vec<Stair>,
    meshes: BTreeMap<TileId, NavMeshData>,
    views: BTreeMap<TileId, GridView>,
    /// Feste Stücke der Treppen, beide Richtungen.
    stair_pieces: BTreeSet<([i32; 3], [i32; 3])>,
    /// Gerade Endstücke vom Zugangspunkt zum Slot.
    slot_pieces: Vec<([i32; 3], [i32; 3])>,
}

fn city() -> &'static City {
    static CITY: OnceLock<City> = OnceLock::new();
    CITY.get_or_init(|| {
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let registry = Registry::load_dir(content).unwrap();
        let (gb, furn) = city_graybox::furnish_registry(&registry, DISTRICT).unwrap();
        let geo = city_graybox::nav_geometry(
            registry.district(DISTRICT).unwrap(),
            registry.district_layout(DISTRICT).unwrap(),
            &gb,
            &furn,
        );
        let meshes: BTreeMap<_, _> = geo
            .tiles
            .iter()
            .map(|t| {
                let mesh = GridBackend.build(&t.input, &geo.settings).unwrap();
                (t.tile, mesh)
            })
            .collect();
        let views = meshes
            .iter()
            .map(|(&t, m)| (t, GridView::decode(m).unwrap()))
            .collect();
        let stair_pieces = geo
            .portals
            .iter()
            .filter(|p| p.kind == EdgeKind::Stairs)
            .flat_map(|p| [[1, 2], [2, 3], [2, 1], [3, 2]].map(|[i, k]| (p, i, k)))
            .map(|(p, i, k): (_, usize, usize)| (p.points[i].point_mm, p.points[k].point_mm))
            .collect();
        let slot_pieces = geo
            .slots
            .iter()
            .flat_map(|s| access_points(&geo, s).map(|a| (a, s.point_mm)))
            .collect();
        City {
            scene: SceneLayout::from_registry(&registry, DISTRICT).unwrap(),
            registry,
            geo,
            stairs: gb.stairs,
            meshes,
            views,
            stair_pieces,
            slot_pieces,
        }
    })
}

/// Zugangspunkte eines Slots auf Bodenhöhe.
fn access_points(geo: &NavGeometry, slot: &NavSlot) -> impl Iterator<Item = [i32; 3]> {
    let y = geo.place(slot.place).unwrap().floor_mm;
    slot.access_mm.iter().map(move |&[x, z]| [x, y, z])
}

impl City {
    fn place(&self, key: &str) -> PlaceId {
        let layout = self.registry.district_layout(DISTRICT).unwrap();
        layout.place_id(key).unwrap_or_else(|| panic!("Ort {key}"))
    }

    fn key(&self, place: PlaceId) -> &str {
        let layout = self.registry.district_layout(DISTRICT).unwrap();
        layout.place_key(place).unwrap()
    }

    fn slot(&self, index: u32) -> &NavSlot {
        &self.geo.slots[index as usize]
    }

    fn slot_name(&self, index: u32) -> String {
        let s = self.slot(index);
        format!("{}/{}", s.object_key, s.slot)
    }

    fn access(&self, slot: u32) -> Vec<[i32; 3]> {
        access_points(&self.geo, self.slot(slot)).collect()
    }

    /// Darf ein Körper, den ein Abbruch an `a` stehen ließ, gerade nach `b`
    /// zurück aufs Netz? Nur, wenn er neben dem Netz steht. Auf dem festen Stück
    /// der Treppe zählt das nicht: Seine Enden liegen auf dem Netz des anderen
    /// Stockwerks.
    fn is_way_back(&self, a: [i32; 3], b: [i32; 3]) -> bool {
        let on_net = |p| self.views.values().any(|v| v.is_walkable_point(p));
        let on_piece = |&(p, q): &_| dist(p, a) + dist(a, q) - dist(p, q) < 4.0;
        let on_stairs = self.stair_pieces.iter().any(on_piece);
        let max = if on_stairs {
            MAX_BACK_ON_STAIRS_MM
        } else if self.slot_pieces.iter().any(on_piece) {
            MAX_BACK_FROM_SLOT_MM
        } else {
            MAX_BACK_MM
        };
        (on_stairs || !on_net(a)) && on_net(b) && dist(a, b) <= max
    }

    /// Standpunkt eines Agenten auf dem Netz.
    fn standpoint(&self, agent: AgentId, place: PlaceId) -> [i32; 3] {
        let place = self.geo.place(place).unwrap();
        self.nearest(place.tile, standpoint_mm(agent, place))
    }

    fn nearest(&self, tile: TileId, p: [i32; 3]) -> [i32; 3] {
        let near = GridBackend.nearest_walkable(&self.meshes[&tile], mm_to_world(p));
        world_to_mm(near.unwrap())
    }

    /// Darf ein Untätiger mit dem Standpunkt `home` an `p` warten? Dort, oder
    /// höchstens 1 m daneben, wo Platz ist und kein Hindernis dazwischen.
    fn is_rest_point(&self, place: PlaceId, home: [i32; 3], p: [i32; 3]) -> bool {
        let place = self.geo.place(place).unwrap();
        let [home2, p2] = [home, p].map(|[x, _, z]| [x, z]);
        let on_raster = || side_points(home).any(|[x, _, z]| [x, z] == p2);
        p == home
            || dist([home[0], 0, home[2]], [p[0], 0, p[2]]) <= REST_RADIUS_MM
                && place.has_room_at(p)
                && self.views[&place.tile].segment_walkable(home2, p2)
                && self.nearest(place.tile, p) == p
                && on_raster()
    }

    fn world(&self) -> SimWorld {
        self.world_of(SEED)
    }

    fn world_of(&self, seed: u64) -> SimWorld {
        let mut sim = SimWorld::new(seed, &self.registry);
        sim.populate_district(&self.registry, DISTRICT).unwrap();
        sim
    }

    fn world_with_nav(&self) -> SimWorld {
        self.with_nav(self.world())
    }

    fn with_nav(&self, mut sim: SimWorld) -> SimWorld {
        sim.set_nav(Arc::new(GridBackend), self.geo.clone())
            .unwrap();
        sim
    }

    /// Abweichung der Höhe von `p` von der Rampe, auf der er steht; auf dem
    /// oberen Boden von diesem.
    fn stair_deviation(&self, p: [i32; 3]) -> i32 {
        let off = |(a, b): ([i32; 3], [i32; 3])| {
            let axis = if a[0] == b[0] { 2 } else { 0 };
            let lane = 2 - axis;
            let along = f64::from(p[axis] - a[axis]) / f64::from(b[axis] - a[axis]);
            if p[lane] != a[lane] {
                return i32::MAX;
            }
            // Hinter dem oberen Ende: der Boden darüber.
            let h = f64::from(a[1]) + f64::from(b[1] - a[1]) * along.clamp(0.0, 1.0);
            if along < 0.0 || along > 1.5 {
                return i32::MAX;
            }
            (f64::from(p[1]) - h).abs().ceil() as i32
        };
        self.stairs
            .iter()
            .map(|st| off(stair_ramps(st)[1]))
            .min()
            .unwrap()
    }
}

fn dist(a: [i32; 3], b: [i32; 3]) -> f64 {
    (0..3)
        .map(|k| (f64::from(a[k]) - f64::from(b[k])).powi(2))
        .sum::<f64>()
        .sqrt()
}

/// Tempo in m/s bei 1×.
fn speed(len_mm: u64, ticks: u64) -> f64 {
    let per_second = TimeScale::X1.ticks_per_real_second().unwrap();
    len_mm as f64 / ticks as f64 * f64::from(per_second) / 1000.0
}

fn clock(t: SimTime) -> String {
    let secs = t.ticks() % SimTime::TICKS_PER_DAY / SimTime::TICKS_PER_SECOND;
    format!(
        "Tag {} {:02}:{:02}:{:02}",
        t.day() + 1,
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

/// Komponente eines Agenten (ohne den Entity-Typ aus `bevy_ecs` zu nennen).
macro_rules! component {
    ($sim:expr, $id:expr, $t:ty) => {{
        let world = $sim.world();
        world.get::<$t>(world.resource::<AgentIndex>().0[&$id])
    }};
}

fn place_of(sim: &SimWorld, id: AgentId) -> PlaceId {
    component!(sim, id, Location).unwrap().place
}

/// Ziel und Ankunft der laufenden Kante.
fn edge_of(sim: &SimWorld, id: AgentId) -> Option<(PlaceId, SimTime)> {
    match component!(sim, id, CurrentTask)?.phase {
        TaskPhase::Travelling {
            next, leg_arrival, ..
        } => Some((next, leg_arrival)),
        _ => None,
    }
}

fn resident(sim: &SimWorld, name: &str) -> AgentId {
    let ids = sim.world().resource::<AgentIndex>().0.keys();
    ids.copied()
        .find(|&id| component!(sim, id, Identity).is_some_and(|i| i.full_name() == name))
        .unwrap_or_else(|| panic!("{name} wohnt nicht in {DISTRICT}"))
}

fn all_agents(sim: &SimWorld) -> Vec<AgentId> {
    let index = sim.world().resource::<AgentIndex>();
    index.0.keys().copied().collect()
}

/// Was ein Agent laut Simulation gerade tut.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Doing {
    Idle,
    /// Unterwegs zur Ankunft in `next`.
    Travel {
        next: PlaceId,
        arrival: SimTime,
    },
    Interact {
        interaction: String,
        slot: Option<u32>,
    },
    Await {
        slot: Option<u32>,
    },
    Queue {
        slot: Option<u32>,
    },
    Wait,
}

impl Doing {
    fn slot(&self) -> Option<u32> {
        match self {
            Self::Interact { slot, .. } | Self::Await { slot } | Self::Queue { slot } => *slot,
            Self::Idle | Self::Travel { .. } | Self::Wait => None,
        }
    }
}

/// Index der Slots nach Objekt.
fn slot_index(object: ObjectId, slot: &str) -> Option<u32> {
    static INDEX: OnceLock<BTreeMap<(ObjectId, String), u32>> = OnceLock::new();
    let index = INDEX.get_or_init(|| {
        let slots = city().geo.slots.iter().zip(0..);
        slots
            .map(|(s, i)| ((object_id(&s.district, &s.object_key), s.slot.clone()), i))
            .collect()
    });
    index.get(&(object, slot.to_owned())).copied()
}

fn doing(sim: &SimWorld, id: AgentId) -> Doing {
    if let Some(a) = component!(sim, id, ActiveInteraction) {
        return Doing::Interact {
            interaction: a.interaction_id.clone(),
            slot: slot_index(a.object_id, &a.slot),
        };
    }
    let Some(task) = component!(sim, id, CurrentTask) else {
        return Doing::Idle;
    };
    match task.phase {
        TaskPhase::Travelling {
            next, leg_arrival, ..
        } => Doing::Travel {
            next,
            arrival: leg_arrival,
        },
        TaskPhase::AwaitingPartners { .. } => Doing::Await {
            slot: (task.target.as_ref()).and_then(|t| slot_index(t.object_id, &t.slot)),
        },
        TaskPhase::Queued { queue, .. } => {
            let position = sim.world().resource::<Queues>().position(id);
            Doing::Queue {
                slot: position.and_then(|p| slot_index(queue, &format!("w{}", p + 1))),
            }
        }
        _ => Doing::Wait,
    }
}

/// Eine Kante, die ein Körper geht.
#[derive(Clone, Debug)]
struct EdgeWalk {
    agent: AgentId,
    from: PlaceId,
    to: PlaceId,
    kind: EdgeKind,
    depart: SimTime,
    /// Dauer in der Simulation.
    ticks: u64,
    len_mm: u64,
    /// Ankunft des Körpers.
    arrive: SimTime,
    start_slot: Option<u32>,
    end_slot: Option<u32>,
}

impl EdgeWalk {
    fn arrival(&self) -> SimTime {
        self.depart + self.ticks
    }

    fn speed(&self) -> f64 {
        speed(self.len_mm, self.ticks)
    }

    fn clamped(&self) -> bool {
        self.arrive != self.arrival()
    }

    fn lag(&self) -> u64 {
        (self.arrive.ticks()).saturating_sub(self.arrival().ticks())
    }

    fn early(&self) -> u64 {
        (self.arrival().ticks()).saturating_sub(self.arrive.ticks())
    }

    fn name(&self) -> String {
        format!("{} → {}", city().key(self.from), city().key(self.to))
    }
}

/// Ein Weg im Raum zu einem Slot.
#[derive(Clone, Debug)]
struct InnerWalk {
    agent: AgentId,
    place: PlaceId,
    depart: SimTime,
    len_mm: u64,
    arrive: SimTime,
    end_slot: u32,
    doing: Doing,
}

/// Warum ein Untätiger losgeht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    /// Er macht seinen Slot frei.
    Slot,
    /// Jemand steht ihm zu nah.
    Sidestep,
    /// Ein Abbruch ließ ihn abseits seiner Ruhepunkte stehen.
    Stranded,
}

/// Weg eines Untätigen zu einem Ruhepunkt.
#[derive(Clone, Debug)]
struct IdleWalk {
    agent: AgentId,
    why: Why,
    /// Abstand des Ziels vom Standpunkt.
    beside_mm: f64,
    place: PlaceId,
    depart: SimTime,
    len_mm: u64,
    arrive: SimTime,
}

/// Ein Untätiger, den ein Abbruch abseits seiner Ruhepunkte stehen ließ.
#[derive(Clone, Debug)]
struct Stranded {
    agent: AgentId,
    /// Ort des Agenten; der Körper kann in einem anderen stehen.
    place: PlaceId,
    from: SimTime,
    /// Letzter Tick, in dem er so stand.
    until: SimTime,
    /// Wo der Körper steht.
    tile: Option<TileId>,
    pos: [i32; 3],
    /// Abstand zum Standpunkt.
    beside_mm: f64,
}

/// Wechsel in dem, was ein Agent tut.
#[derive(Clone, Debug)]
struct Event {
    at: SimTime,
    agent: AgentId,
    place: PlaceId,
    doing: Doing,
}

impl Why {
    const ALL: [Self; 3] = [Self::Slot, Self::Sidestep, Self::Stranded];
}

/// Zuletzt gesehener Stand eines Körpers.
struct Track {
    pos: [i32; 3],
    leg: Option<LegPath>,
    at_slot: Option<u32>,
    place: PlaceId,
    doing: Doing,
    /// Ticks in Folge, die der Körper untätig an einem Slot steht.
    idle_at_slot: u64,
    /// In diesem Tick aufgestuft.
    fresh: bool,
    /// Steht untätig in seinem Ort an einem Ruhepunkt.
    resting: bool,
}

impl Track {
    /// Slot, an dem der Körper steht oder zu dem er geht.
    fn bound_for(&self) -> Option<u32> {
        self.leg.as_ref().map_or(self.at_slot, |leg| leg.end_slot)
    }

    /// Fährt gerade Tram oder ist in der Außenwelt: im Bild nicht zu sehen.
    fn hidden(&self) -> bool {
        let geo = &city().geo;
        let rides = match self.doing {
            Doing::Travel { next, .. } => geo.portal_between(self.place, next).is_none(),
            _ => false,
        };
        rides || geo.place(self.place).is_none()
    }

    /// Was der Körper tut, für die Zählung der Überdeckungen.
    fn kind(&self) -> &'static str {
        match (&self.doing, self.bound_for(), &self.leg) {
            (Doing::Travel { .. }, ..) => "Kante",
            (Doing::Idle, _, Some(_)) => "untätig, geht",
            (Doing::Idle, Some(_), None) => "untätig am Slot",
            (Doing::Idle, None, None) => "untätig, steht",
            (_, Some(_), Some(_)) => "zum Slot",
            (_, Some(_), None) => "am Slot",
            (_, None, _) => "ohne Slot",
        }
    }
}

/// Welt mit Körpern unter Beobachtung.
struct Walk {
    sim: SimWorld,
    /// Derselbe Lauf ohne Körper (LOD 2), Tick für Tick verglichen.
    twin: Option<SimWorld>,
    tracks: BTreeMap<AgentId, Track>,
    events: Vec<Event>,
    edges: Vec<EdgeWalk>,
    inner: Vec<InnerWalk>,
    idle: Vec<IdleWalk>,
    /// Gestrandete, nach Beginn; die Zahl zeigt auf den laufenden Fall.
    stranded: Vec<Stranded>,
    stranded_now: BTreeMap<AgentId, usize>,
    /// Ticks in Folge, die ein Ruhender näher als [`REST_GAP_MM`] bei einem
    /// anderen Körper steht, und das längste Mal. Eine Suche ohne freien Punkt
    /// (`crowded`) beginnt die Zählung neu.
    close: BTreeMap<[AgentId; 2], u64>,
    max_close: u64,
    crowded: u64,
    /// Ankünfte ohne Körperweg: Agent, alter und neuer Ort.
    rides: Vec<(SimTime, AgentId, PlaceId, PlaceId)>,
    /// Netz-Segmente aller Wege und feste Stücke (Treppe, Slot, zurück aufs
    /// Netz).
    segments: u64,
    fixed: [u64; 3],
    /// Wege, die vor ihrer Ankunft ersetzt wurden oder mit dem Task endeten.
    replaced: u64,
    cut: u64,
    /// Agenten-Ticks, in denen Körper an einem Warteplatz stehen.
    queue_ticks: u64,
    /// Längste Zeit eines Untätigen am Slot.
    max_idle_at_slot: u64,
    /// Paar-Ticks mit weniger als [`NEAR_MM`] Abstand, nach dem, was die
    /// beiden tun, und davon die auf demselben Punkt.
    near: BTreeMap<[&'static str; 2], u64>,
    same_point: u64,
    /// Punkte aller Körper, nur mit einem einzelnen Agenten.
    passed: Vec<(SimTime, [i32; 3])>,
    max_step: f64,
    max_height: i32,
    faults: Vec<String>,
    wall: Duration,
    /// Größter erlaubter Verzug eines Körpers.
    max_lag: u64,
    /// Körper kommen und gehen mit der LOD-Zuweisung.
    assigned: bool,
    /// Aufstufungen in Ruhe, unterwegs und davon im Tick der Ankunft;
    /// Abstufungen.
    raised: [u64; 3],
    dropped: u64,
    /// Waagerechter Abstand in mm zwischen der Linie der Ansicht und dem
    /// Beginn des Körpers, je Aufstufung unterwegs.
    offsets: Vec<(f64, AgentId, PlaceId, PlaceId)>,
}

impl Walk {
    fn new(sim: SimWorld) -> Self {
        Self {
            sim,
            twin: None,
            tracks: BTreeMap::new(),
            events: Vec::new(),
            edges: Vec::new(),
            inner: Vec::new(),
            idle: Vec::new(),
            stranded: Vec::new(),
            stranded_now: BTreeMap::new(),
            close: BTreeMap::new(),
            max_close: 0,
            crowded: 0,
            rides: Vec::new(),
            segments: 0,
            fixed: [0; 3],
            replaced: 0,
            cut: 0,
            queue_ticks: 0,
            max_idle_at_slot: 0,
            near: BTreeMap::new(),
            same_point: 0,
            passed: Vec::new(),
            max_step: 0.0,
            max_height: 0,
            faults: Vec::new(),
            wall: Duration::ZERO,
            max_lag: MAX_LAG_TICKS,
            assigned: false,
            raised: [0; 3],
            dropped: 0,
            offsets: Vec::new(),
        }
    }

    /// Ein Agent in LOD 0 ab `from`, mit Sprung bis dahin.
    fn single(name: &str, from: SimTime) -> (Self, AgentId) {
        let mut sim = city().world_with_nav();
        sim.run_until(from, true);
        let id = resident(&sim, name);
        let mut walk = Self::new(sim);
        walk.raise(id).unwrap();
        (walk, id)
    }

    fn raise(&mut self, id: AgentId) -> Result<(), LodError> {
        self.sim.set_full_for_test(id)?;
        let track = self.look(id);
        self.tracks.insert(id, track);
        Ok(())
    }

    fn look(&self, id: AgentId) -> Track {
        let body = self.sim.body(id).unwrap();
        Track {
            pos: body.pos_mm,
            leg: body.leg.clone(),
            at_slot: body.at_slot,
            place: place_of(&self.sim, id),
            doing: doing(&self.sim, id),
            idle_at_slot: 0,
            fresh: false,
            resting: false,
        }
    }

    /// Reicht einen Intent für diesen Tick an beide Läufe.
    fn push(&mut self, intent: Intent) {
        for sim in [Some(&mut self.sim), self.twin.as_mut()]
            .into_iter()
            .flatten()
        {
            sim.push_intent(sim.now(), intent.clone()).unwrap();
        }
    }

    /// Ort und Tätigkeit aller, die noch keinen Körper haben.
    fn without_body(&self) -> Vec<(AgentId, PlaceId, Doing)> {
        all_agents(&self.sim)
            .into_iter()
            .filter(|id| !self.tracks.contains_key(id))
            .map(|id| (id, place_of(&self.sim, id), doing(&self.sim, id)))
            .collect()
    }

    /// Beobachtet ab jetzt, wer im Tick `t` einen Körper bekam, und nicht mehr,
    /// wer ihn verlor. `before` ist der Stand vor dem Tick: Daraus folgt, wo
    /// der Körper beginnen muss.
    fn follow_assignment(&mut self, t: SimTime, before: Vec<(AgentId, PlaceId, Doing)>) {
        let c = city();
        let had = self.tracks.len();
        self.tracks.retain(|&id, _| self.sim.body(id).is_some());
        self.dropped += (had - self.tracks.len()) as u64;
        for (id, place, doing) in before {
            let Some(body) = self.sim.body(id) else {
                continue;
            };
            let slot = doing.slot();
            let pos = match (&doing, slot) {
                (Doing::Travel { next, arrival }, _) => {
                    self.raised[1] += 1;
                    if t == *arrival {
                        self.raised[2] += 1;
                    } else if edge_of(&self.sim, id) == Some((*next, *arrival)) {
                        let cost = c.scene.edge(place, *next).unwrap().cost_ticks;
                        let elapsed = cost - (*arrival - t);
                        let line = c.scene.leg(id, place, *next).unwrap();
                        let shown = point_on_leg(&line, elapsed as f32 / cost as f32);
                        let [x, _, z] = world_to_mm(shown.position);
                        let start = body.leg.as_ref().map_or(body.pos_mm, |l| l.points_mm[0]);
                        let offset = dist([start[0], 0, start[2]], [x, 0, z]);
                        self.offsets.push((offset, id, place, *next));
                    }
                    body.pos_mm
                }
                (_, Some(slot)) => {
                    self.raised[0] += 1;
                    c.slot(slot).point_mm
                }
                (_, None) => {
                    self.raised[0] += 1;
                    c.standpoint(id, place)
                }
            };
            let track = Track {
                pos,
                leg: None,
                at_slot: slot,
                place,
                doing,
                idle_at_slot: 0,
                fresh: true,
                resting: false,
            };
            self.tracks.insert(id, track);
        }
    }

    fn stats(&self) -> NavStats {
        self.sim.nav_stats()
    }

    fn fault(&mut self, id: AgentId, t: SimTime, what: String) {
        self.faults.push(format!("{} {id:?}: {what}", clock(t)));
    }

    /// Ein Tick mit allen Prüfungen.
    fn step(&mut self) {
        let t = self.sim.now();
        let before = self.assigned.then(|| self.without_body());
        let start = Instant::now();
        self.sim.step();
        self.wall += start.elapsed();
        if let Some(before) = before {
            self.follow_assignment(t, before);
        }
        let ids: Vec<AgentId> = self.tracks.keys().copied().collect();
        for id in ids {
            self.observe(id, t);
        }
        self.count_near(t);
        if let Some(mut twin) = self.twin.take() {
            twin.run_until(t + 1, true);
            for id in all_agents(&twin) {
                let of = |sim: &SimWorld| {
                    component!(sim, id, Location).map(|l| (l.place, edge_of(sim, id)))
                };
                if of(&twin) != of(&self.sim) {
                    let what = format!("LOD 2 {:?}, LOD 0 {:?}", of(&twin), of(&self.sim));
                    self.fault(id, t, what);
                }
            }
            if (t + 1).ticks().is_multiple_of(SimTime::TICKS_PER_DAY)
                && twin.state_hash() != self.sim.state_hash_masked()
            {
                self.faults
                    .push(format!("{}: maskierter Hash anders", clock(t)));
            }
            self.twin = Some(twin);
        }
    }

    /// Zählt Körper, die einander zu nah kommen. Zwei am selben Slot sind ein
    /// Befund: Die Simulation vergibt ihn nur einmal.
    fn count_near(&mut self, t: SimTime) {
        let tracks: Vec<(&AgentId, &Track)> = self.tracks.iter().collect();
        let mut double = Vec::new();
        let mut close = BTreeMap::new();
        for (i, (id, a)) in tracks.iter().enumerate() {
            for (other, b) in &tracks[i + 1..] {
                // Billige Vorprüfung, die Paare sind viele.
                let apart = |k: usize| f64::from((a.pos[k] - b.pos[k]).abs()) >= REST_GAP_MM;
                if apart(0) || apart(1) || apart(2) || dist(a.pos, b.pos) >= REST_GAP_MM {
                    continue;
                }
                if a.hidden() || b.hidden() {
                    continue;
                }
                // Neben einem Stehenden weicht jeder, der an einem Ruhepunkt
                // steht.
                if a.leg.is_none() && b.leg.is_none() && (a.resting || b.resting) {
                    let pair = [**id, **other];
                    let ticks = self.close.get(&pair).map_or(1, |n| n + 1);
                    close.insert(pair, ticks);
                }
                if dist(a.pos, b.pos) >= NEAR_MM {
                    continue;
                }
                let mut kinds = [a.kind(), b.kind()];
                kinds.sort_unstable();
                *self.near.entry(kinds).or_default() += 1;
                self.same_point += u64::from(a.pos == b.pos);
                if a.at_slot.is_some() && a.at_slot == b.at_slot {
                    double.push((**id, format!("zwei Körper an Slot {:?}", a.at_slot)));
                }
            }
        }
        let longest = close.values().copied().max().unwrap_or(0);
        self.max_close = self.max_close.max(longest);
        let crowded = self.stats().crowded;
        if crowded > self.crowded {
            self.crowded = crowded;
            close.clear();
        }
        for (&[id, other], &ticks) in &close {
            if ticks == MAX_CLOSE_TICKS + 1 {
                double.push((id, format!("steht zu lange zu nah an {other:?}")));
            }
        }
        self.close = close;
        for (id, what) in double {
            self.fault(id, t, what);
        }
    }

    /// Steht ein Untätiger abseits seiner Ruhepunkte? Dort ließ ihn ein Abbruch
    /// stehen, bis er etwas Neues tut oder heimgeht. Länger als bis zur nächsten
    /// Prüfung ist ein Befund.
    fn watch_stranded(&mut self, id: AgentId, t: SimTime, new: &mut Track) {
        let c = city();
        let tile = self.sim.body(id).unwrap().tile;
        let stands = new.doing == Doing::Idle && new.leg.is_none() && new.at_slot.is_none();
        if let Some(place) = c.geo.place(new.place).filter(|_| stands) {
            let home = c.standpoint(id, new.place);
            new.resting = tile == Some(place.tile) && c.is_rest_point(new.place, home, new.pos);
            if !new.resting {
                let at = *self.stranded_now.entry(id).or_insert_with(|| {
                    self.stranded.push(Stranded {
                        agent: id,
                        place: new.place,
                        from: t,
                        until: t,
                        tile,
                        pos: new.pos,
                        beside_mm: dist(home, new.pos),
                    });
                    self.stranded.len() - 1
                });
                let case = &mut self.stranded[at];
                case.until = t;
                if t - case.from == MAX_STRANDED_TICKS {
                    self.fault(id, t, format!("bleibt gestrandet an {:?}", new.pos));
                }
                return;
            }
        }
        self.stranded_now.remove(&id);
    }

    fn run_to(&mut self, end: SimTime) {
        while self.sim.now() < end {
            self.step();
        }
    }

    fn observe(&mut self, id: AgentId, t: SimTime) {
        let c = city();
        let mut new = self.look(id);
        let old = self.tracks.remove(&id).unwrap();
        let body = self.sim.body(id).unwrap().clone();

        let ride = new.place != old.place && c.geo.portal_between(old.place, new.place).is_none();
        if ride {
            self.rides.push((t, id, old.place, new.place));
            if c.geo.place(new.place).is_some() && old.leg.is_none() {
                let at = c.standpoint(id, new.place);
                let start = body.leg.as_ref().map_or(body.pos_mm, |l| l.points_mm[0]);
                if start != at || body.at_slot.is_some() {
                    self.fault(id, t, format!("nach der Fahrt an {start:?} statt {at:?}"));
                }
            }
        } else {
            let step = dist(old.pos, new.pos);
            self.max_step = self.max_step.max(step);
            if step > MAX_STEP_MM {
                self.fault(id, t, format!("Sprung um {step:.0} mm"));
            }
        }
        if c.geo.place(new.place).is_none() && (body.tile.is_some() || body.leg.is_some()) {
            self.fault(id, t, "Körper in einem Ort ohne Kachel".into());
        }

        // Ende des alten Wegs. `slot` ist der Slot, an dem der Körper steht,
        // bevor ein neuer Weg beginnt.
        let started = new.leg != old.leg && new.leg.is_some();
        let mut slot = old.at_slot;
        if let Some(leg) = old.leg.as_ref().filter(|_| new.leg != old.leg) {
            if t >= leg.arrive {
                slot = leg.end_slot;
                let end = *leg.points_mm.last().unwrap();
                if !ride && new.pos != end {
                    self.fault(id, t, format!("Weg endet an {:?} statt {end:?}", new.pos));
                }
            } else {
                slot = None;
                match started {
                    true => self.replaced += 1,
                    false => self.cut += 1,
                }
            }
        } else if old.leg.is_none() && !ride && new.pos != old.pos {
            self.fault(id, t, "Körper bewegt sich ohne Weg".into());
        }
        if !started && new.leg.is_none() && !ride {
            if body.at_slot != slot {
                self.fault(id, t, format!("at_slot {:?} statt {slot:?}", body.at_slot));
            }
            if let Some(s) = slot {
                let s = c.slot(s);
                if body.pos_mm != s.point_mm || body.yaw_cdeg != s.yaw_cdeg {
                    self.fault(id, t, format!("steht nicht richtig an {}", s.object_key));
                }
            }
        }
        if let Some(leg) = new.leg.as_ref().filter(|_| started) {
            self.check_leg(id, t, leg, slot);
            // Wer im Tick seiner Ankunft aufstieg, geht die Kante noch zu Ende, auch ohne
            // Slot als Ziel (ein Gang in der Freizeit, Notiz 0067).
            let arriving = match old.doing {
                Doing::Travel { next, arrival } if old.fresh && t == arrival => {
                    (new.place == next).then_some(old.place)
                }
                _ => None,
            };
            // Ein Abbruch auf der Kante löscht den Weg, auch den zu einem Slot.
            // Ein Test kann ihn vor einem Tick auslösen, in dem der Körper schon
            // heimgeht.
            let halted = matches!(old.doing, Doing::Travel { .. })
                && (new.doing == Doing::Idle && new.place == old.place)
                && old.leg.as_ref().is_some_and(|l| t < l.arrive);
            let bound = old.bound_for().filter(|_| !halted);
            self.record_leg(id, t, leg, (slot, bound), arriving, &new);
        }
        // Wer nichts zu tun hat, macht seinen Slot frei.
        if new.doing == Doing::Idle && new.leg.is_none() && new.at_slot.is_some() {
            new.idle_at_slot = old.idle_at_slot + 1;
            self.max_idle_at_slot = self.max_idle_at_slot.max(new.idle_at_slot);
            if new.idle_at_slot == MAX_IDLE_AT_SLOT + 1 {
                self.fault(id, t, format!("bleibt untätig an {:?}", new.at_slot));
            }
        }
        // Der Slot der Simulation, nicht nur das Ende des eigenen Wegs.
        // Handgriffe an Gegenständen haben im Content keinen Slot (`slot: ""`,
        // Issue #79); dann steht auch der Körper an keinem.
        let with_item = matches!(&new.doing, Doing::Interact { interaction, slot: None }
            if interaction.starts_with("item."));
        if let Doing::Interact { slot, .. } | Doing::Await { slot } | Doing::Queue { slot } =
            &new.doing
            && c.geo.place(new.place).is_some()
            && ((slot.is_none() && !with_item) || new.bound_for() != *slot)
        {
            let what = format!("{:?}, Körper an/nach {:?}", new.doing, new.bound_for());
            self.fault(id, t, what);
        }
        self.check_position(id, t, &new, new.leg.as_ref().or(old.leg.as_ref()));
        self.watch_stranded(id, t, &mut new);

        if let Some(s) = body.at_slot
            && c.slot(s).object_key.contains("queue")
        {
            self.queue_ticks += 1;
        }
        if self.tracks.is_empty() {
            self.passed.push((t, new.pos));
        }
        if new.doing != old.doing || new.place != old.place {
            self.events.push(Event {
                at: t,
                agent: id,
                place: new.place,
                doing: new.doing.clone(),
            });
        }
        self.tracks.insert(id, new);
    }

    /// Jedes Segment liegt auf dem Netz oder ist ein erlaubtes festes Stück.
    fn check_leg(&mut self, id: AgentId, t: SimTime, leg: &LegPath, slot: Option<u32>) {
        let c = city();
        if leg.depart != t {
            self.fault(id, t, format!("Weg beginnt um {:?}", leg.depart));
        }
        let last = leg.tiles.len() - 1;
        for (i, tile) in leg.tiles.iter().enumerate() {
            let (a, b) = (leg.points_mm[i], leg.points_mm[i + 1]);
            if let Some(tile) = tile {
                self.segments += 1;
                let view = &c.views[tile];
                let on = view.segment_walkable([a[0], a[2]], [b[0], b[2]])
                    && view.is_walkable_point(a)
                    && view.is_walkable_point(b);
                if !on {
                    self.fault(id, t, format!("nicht begehbar in {tile:?}: {a:?} → {b:?}"));
                }
                continue;
            }
            let from_slot =
                || slot.is_some_and(|s| a == c.slot(s).point_mm && c.access(s).contains(&b));
            let to_slot = || {
                (leg.end_slot).is_some_and(|s| b == c.slot(s).point_mm && c.access(s).contains(&a))
            };
            if c.stair_pieces.contains(&(a, b)) {
                self.fixed[0] += 1;
            } else if i == last && to_slot() || i == 0 && from_slot() {
                self.fixed[1] += 1;
            } else if i == 0 && slot.is_none() && c.is_way_back(a, b) {
                self.fixed[2] += 1;
            } else {
                self.fault(id, t, format!("unerlaubtes festes Stück {a:?} → {b:?}"));
            }
        }
        if let Some(s) = leg.end_slot
            && leg.points_mm.last() != Some(&c.slot(s).point_mm)
        {
            self.fault(id, t, format!("Weg endet nicht an {}", c.slot_name(s)));
        }
    }

    /// Dauer eines neuen Wegs: Kante in der Zeit der Simulation, begrenzt auf
    /// 32 bis 120 mm je Tick; im Raum 16 Ticks je Meter. `bound` ist der
    /// Slot, an dem der Körper vorher stand oder zu dem er ging, `arriving` der
    /// Ort, aus dem er eben ankam, wenn der Weg noch zu dieser Kante gehört.
    fn record_leg(
        &mut self,
        id: AgentId,
        t: SimTime,
        leg: &LegPath,
        (start_slot, bound): (Option<u32>, Option<u32>),
        arriving: Option<PlaceId>,
        now: &Track,
    ) {
        let len_mm = leg.total_mm();
        let took = leg.arrive - leg.depart;
        let edge = match (&now.doing, arriving) {
            (&Doing::Travel { next, arrival }, _) => Some((now.place, next, arrival)),
            (_, Some(from)) => Some((from, now.place, t)),
            _ => None,
        };
        if let Some((from, next, arrival)) = edge {
            let ticks = arrival - t;
            let shortest = len_mm.div_ceil(120).max(1);
            let longest = (len_mm / 32).max(shortest);
            let expected = ticks.max(shortest).min(longest);
            if took != expected {
                self.fault(id, t, format!("Kante dauert {took} statt {expected} Ticks"));
            }
            let Some(portal) = city().geo.portal_between(from, next) else {
                return self.fault(id, t, "Weg auf einer Kante ohne Portal".into());
            };
            let walk = EdgeWalk {
                agent: id,
                from,
                to: next,
                kind: portal.kind,
                depart: t,
                ticks,
                len_mm,
                arrive: leg.arrive,
                start_slot,
                end_slot: leg.end_slot,
            };
            if walk.lag() > self.max_lag {
                self.fault(
                    id,
                    t,
                    format!("Verzug {} Ticks: {}", walk.lag(), walk.name()),
                );
            }
            self.edges.push(walk);
        } else {
            let expected = (len_mm * 16).div_ceil(1000).max(1);
            if took != expected {
                self.fault(
                    id,
                    t,
                    format!("Innenweg dauert {took} statt {expected} Ticks"),
                );
            }
            let Some(end_slot) = leg.end_slot else {
                // Nur ein Untätiger geht im Raum ohne Slot als Ziel: von
                // seinem Slot (oder dem Weg dorthin), von einem Ruhepunkt zu
                // einem anderen oder von dort, wo ihn ein Abbruch stehen ließ.
                let c = city();
                let end = *leg.points_mm.last().unwrap();
                let home = c.standpoint(id, now.place);
                let why = match bound {
                    Some(_) => Why::Slot,
                    None if c.is_rest_point(now.place, home, leg.points_mm[0]) => Why::Sidestep,
                    None => Why::Stranded,
                };
                if now.doing != Doing::Idle || !c.is_rest_point(now.place, home, end) {
                    let what = format!("Innenweg ohne Slot: {:?} von {bound:?}", now.doing);
                    self.fault(id, t, format!("{what} nach {end:?}, Standpunkt {home:?}"));
                }
                self.idle.push(IdleWalk {
                    agent: id,
                    why,
                    beside_mm: dist(home, end),
                    place: now.place,
                    depart: t,
                    len_mm,
                    arrive: leg.arrive,
                });
                return;
            };
            self.inner.push(InnerWalk {
                agent: id,
                place: now.place,
                depart: t,
                len_mm,
                arrive: leg.arrive,
                end_slot,
                doing: now.doing.clone(),
            });
        }
    }

    /// Der Körper steht jetzt auf dem Netz oder über einem festen Stück.
    fn check_position(&mut self, id: AgentId, t: SimTime, now: &Track, leg: Option<&LegPath>) {
        let Some(leg) = leg else { return };
        let c = city();
        let p = now.pos;
        // Segment zur gelaufenen Länge, unabhängig von `LegPath::position`.
        let (took, all) = (t.min(leg.arrive) - leg.depart, leg.arrive - leg.depart);
        let walked = leg.total_mm() * took / all;
        let i = (0..leg.tiles.len())
            .find(|&i| walked < leg.cum_len_mm[i + 1])
            .unwrap_or(leg.tiles.len() - 1);
        let (a, b) = (leg.points_mm[i], leg.points_mm[i + 1]);
        let off = dist(a, p) + dist(p, b) - dist(a, b);
        if off > 4.0 {
            self.fault(id, t, format!("{p:?} liegt nicht auf {a:?} → {b:?}"));
        }
        let height = match leg.tiles[i] {
            Some(tile) => {
                let view = &c.views[&tile];
                if !view.is_walkable_point(p) {
                    self.fault(id, t, format!("{p:?} nicht begehbar in {tile:?}"));
                }
                (view
                    .cell_at(p[0], p[2])
                    .and_then(|cell| view.height_mm(cell)))
                .map(|h| (h - p[1]).abs())
            }
            None if c.stair_pieces.contains(&(a, b)) => Some(c.stair_deviation(p)),
            None => None,
        };
        if let Some(h) = height {
            self.max_height = self.max_height.max(h);
            if h > MAX_HEIGHT_MM {
                self.fault(id, t, format!("{p:?} {h} mm neben dem Boden"));
            }
        }
    }

    /// Keine Befunde, keine Festhänger, kein versetztes Ziel: In geprüftem
    /// Content ist jeder Slot erreichbar.
    fn assert_clean(&self) {
        let head: Vec<_> = self.faults.iter().take(12).collect();
        let n = self.faults.len();
        assert!(self.faults.is_empty(), "{n} Befunde, zuerst {head:#?}");
        let stats = self.stats();
        assert_eq!((stats.stuck(), stats.displaced), (0, 0), "{stats:?}");
        assert!(self.segments > 0, "kein Weg beobachtet");
        let walks = [stats.idle, stats.sidesteps, stats.sent_home];
        assert_eq!(
            walks,
            Why::ALL.map(|why| self.idle_walks(why).count() as u64)
        );
    }

    fn idle_walks(&self, why: Why) -> impl Iterator<Item = &IdleWalk> {
        self.idle.iter().filter(move |i| i.why == why)
    }

    fn events_of(&self, id: AgentId) -> impl Iterator<Item = &Event> {
        self.events.iter().filter(move |e| e.agent == id)
    }
}

impl Walk {
    /// Wie oft und wie lange jemand strandet und wie oft jemand ausweicht (nur
    /// Ausgabe).
    fn print_resting(&self) {
        let c = city();
        let sidesteps: Vec<&IdleWalk> = self.idle_walks(Why::Sidestep).collect();
        let beside = self.idle.iter().filter(|i| i.beside_mm > 0.0).count();
        let mut per_agent: BTreeMap<AgentId, u64> = BTreeMap::new();
        for i in &sidesteps {
            *per_agent.entry(i.agent).or_default() += 1;
        }
        println!(
            "Ausgewichen {}, höchstens {} je Bewohner; {beside} Ziele neben dem Standpunkt, \
             kein freier Punkt {}, zu nah höchstens {} Ticks",
            sidesteps.len(),
            per_agent.values().max().unwrap_or(&0),
            self.stats().crowded,
            self.max_close
        );
        let ticks = |s: &Stranded| s.until - s.from + 1;
        let long = self.stranded.iter().filter(|s| ticks(s) > 1);
        let [_, median, max] = match self.stranded.is_empty() {
            true => [0.0; 3],
            false => min_median_max(self.stranded.iter().map(|s| ticks(s) as f64)),
        };
        println!(
            "Gestrandet {}, davon {} länger als 1 Tick, Median {median}, höchstens {max} Ticks, \
             {} gehen heim: Zeit | Ort des Körpers | Ticks | mm neben dem Standpunkt | Agent",
            self.stranded.len(),
            long.count(),
            self.stats().sent_home
        );
        for s in &self.stranded {
            let place = c.geo.places.iter().find(|p| Some(p.tile) == s.tile);
            println!(
                "{} | {} | {} | {:.0} | {} | {:?}",
                clock(s.from),
                place.map_or("–", |p| c.key(p.place)),
                ticks(s),
                s.beside_mm,
                s.agent.raw(),
                s.pos
            );
        }
    }
}

/// Kleinster, mittlerer und größter Wert.
fn min_median_max(values: impl Iterator<Item = f64>) -> [f64; 3] {
    let mut v: Vec<f64> = values.collect();
    v.sort_unstable_by(f64::total_cmp);
    [v[0], v[v.len() / 2], v[v.len() - 1]]
}

const KINDS: [(EdgeKind, &str); 4] = [
    (EdgeKind::Door, "Tür"),
    (EdgeKind::Passage, "Durchgang"),
    (EdgeKind::Stairs, "Treppe"),
    (EdgeKind::Sidewalk, "Gehweg"),
];

/// Abnahme 2 und 4: jede Kante mit jedem Bewohner von Standpunkt zu
/// Standpunkt, ohne Klemme: echter Weg durch die Dauer der Simulation, 31,25
/// bis 125 mm je Tick (0,94 bis 3,75 m/s bei 1×). Alle Wege liegen auf dem Netz.
///
/// Der Weg hängt nur über die `AgentId` (Standpunkt) am Bewohner, und die
/// hängt nicht am Startwert der Welt: Ein Startwert deckt alle Bewohner ab.
#[test]
fn tempo_je_kante() {
    let c = city();
    let mut walk = Walk::new(c.world_with_nav());
    let mut agents = all_agents(&walk.sim);
    agents.retain(|&id| component!(walk.sim, id, Identity).is_some());
    let mut rows: Vec<(&str, String, u64, AgentId, u64)> = Vec::new();
    let mut csv = String::from("von;nach;art;ticks;agent;mm;m_je_s\n");
    for &((from, to), _) in &c.geo.pair_portal {
        let kind = c.geo.portal_between(from, to).unwrap().kind;
        let kind = KINDS.iter().find(|(k, _)| *k == kind).unwrap().1;
        // Wegkosten der Kante, für jeden Ort mit Zutritt.
        let access = AccessContext {
            unlocked_places: [to].into_iter().collect(),
            ..AccessContext::default()
        };
        let places = walk.sim.world().resource::<PlaceIndex>();
        let ticks = places.leg_ticks(from, to, &access).unwrap();
        for &id in &agents {
            let end = LegEnd::Standpoint;
            let (leg, fallbacks, displaced) = (walk.sim)
                .leg_path_for_test(id, from, to, end, ticks)
                .unwrap();
            let bent = (fallbacks, displaced);
            assert_eq!(bent, (0, 0), "{} → {} {id:?}", c.key(from), c.key(to));
            walk.check_leg(id, SimTime(0), &leg, None);
            let len = leg.total_mm();
            let (a, b) = (c.key(from), c.key(to));
            let v = speed(len, ticks);
            writeln!(csv, "{a};{b};{kind};{ticks};{};{len};{v:.3}", id.raw()).unwrap();
            rows.push((kind, format!("{a} → {b}"), ticks, id, len));
        }
    }
    walk.assert_clean();
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("lod0_tempo.csv");
    std::fs::write(&path, csv).unwrap();
    println!(
        "Tempo je Kante, Standpunkt zu Standpunkt: {}",
        path.display()
    );
    println!(
        "{} Kanten × {} Bewohner",
        c.geo.pair_portal.len(),
        agents.len()
    );
    for (_, kind) in KINDS {
        let of_kind = || rows.iter().filter(|r| r.0 == kind);
        if of_kind().count() > 0 {
            let [min, median, max] = min_median_max(of_kind().map(|r| speed(r.4, r.2)));
            println!(
                "{kind}: {} Wege, {min:.2} / {median:.2} / {max:.2} m/s",
                of_kind().count()
            );
        }
    }
    rows.sort_by(|a, b| speed(a.4, a.2).total_cmp(&speed(b.4, b.2)));
    for (kind, name, ticks, id, len) in rows.iter().take(8).chain(rows.iter().rev().take(8)) {
        println!(
            "{kind} {name}: {ticks} Ticks, {len} mm, {:.3} m/s, {id:?}",
            speed(*len, *ticks)
        );
    }
    assert_eq!(rows.len(), c.geo.pair_portal.len() * agents.len());
    // Untergrenze 31,25 mm je Tick, Obergrenze 125 mm.
    let wrong: Vec<_> = rows
        .iter()
        .filter(|(_, _, ticks, _, len)| 4 * len <= 125 * ticks || *len >= 125 * ticks)
        .collect();
    assert!(
        wrong.is_empty(),
        "außerhalb 31,25–125 mm je Tick: {wrong:?}"
    );
}

/// Alle Bewohner drei Tage in LOD 0, dazu derselbe Lauf in LOD 2. Einmal
/// gerechnet, von mehreren Tests gelesen.
fn three_days() -> &'static Walk {
    static RUN: OnceLock<Walk> = OnceLock::new();
    RUN.get_or_init(|| {
        let seed = std::env::var("LOD0_SEED").map_or(SEED, |s| s.parse().unwrap());
        println!("Seed {seed}");
        let c = city();
        let mut walk = Walk::new(c.with_nav(c.world_of(seed)));
        walk.twin = Some(c.world_of(seed));
        // Zu Beginn ist niemand unterwegs.
        for id in all_agents(&walk.sim) {
            walk.raise(id).unwrap();
        }
        for day in 1..=3 {
            walk.run_to(SimTime::at(day, 0, 0));
            println!("bis {}: {:?}", clock(walk.sim.now()), walk.stats());
        }
        walk
    })
}

/// Peter Schwarz am Dienstag ab 03:15 in LOD 0, bis er das zweite Mal hinter
/// der Theke steht.
fn baker_tuesday() -> &'static (Walk, AgentId) {
    static RUN: OnceLock<(Walk, AgentId)> = OnceLock::new();
    RUN.get_or_init(|| {
        let (mut walk, id) = Walk::single(BAKER, SimTime::at(1, 3, 15));
        walk.run_to(SimTime::at(1, 7, 30));
        (walk, id)
    })
}

fn print_edge(e: &EdgeWalk) {
    let slot = |s: Option<u32>| s.map_or("–".into(), |s| city().slot_name(s));
    println!(
        "{} | {} | {} | {} | {:.2} | {:.2} | {} | {} | {}",
        clock(e.depart),
        e.name(),
        e.ticks,
        e.arrive - e.depart,
        e.len_mm as f64 / 1000.0,
        e.speed(),
        slot(e.start_slot),
        slot(e.end_slot),
        e.agent.raw(),
    );
}

/// Abnahme 1: Der Bäcker geht am Dienstag vom Bett über Bad, Treppenhaus,
/// Gehweg und Straße zum Ofen und zur Theke. Jeder Punkt liegt auf dem Netz
/// oder auf einem festen Stück, an jedem Slot steht er richtig.
#[test]
fn baecker_dienstag() {
    let c = city();
    let (walk, id) = baker_tuesday();
    println!("Bäcker: Zeit | Ort | Tätigkeit | Platz");
    for e in walk.events_of(*id) {
        let (what, slot) = match &e.doing {
            Doing::Interact { interaction, slot } => (interaction.clone(), *slot),
            Doing::Travel { next, .. } => (format!("geht nach {}", c.key(*next)), None),
            Doing::Await { slot } => ("wartet auf Mitakteur".into(), *slot),
            Doing::Queue { slot } => ("steht an".into(), *slot),
            Doing::Wait => ("wartet".into(), None),
            Doing::Idle => ("untätig".into(), None),
        };
        let slot = slot.map_or("–".into(), |s| c.slot_name(s));
        println!("{} | {} | {what} | {slot}", clock(e.at), c.key(e.place));
    }
    println!("Kanten: Zeit | Kante | Ticks | Ticks Körper | m | m/s | Start | Ende | Agent");
    walk.edges.iter().for_each(print_edge);
    println!("Innenwege: Zeit | Ort | m | Ticks | Ziel");
    for i in &walk.inner {
        let (at, place, slot) = (clock(i.depart), c.key(i.place), c.slot_name(i.end_slot));
        let ticks = i.arrive - i.depart;
        println!(
            "{at} | {place} | {:.2} | {ticks} | {slot}",
            i.len_mm as f64 / 1000.0
        );
    }
    println!("Untätig zum Ruhepunkt: Zeit | Ort | m | Ticks");
    for i in &walk.idle {
        let (at, place, ticks) = (clock(i.depart), c.key(i.place), i.arrive - i.depart);
        println!("{at} | {place} | {:.2} | {ticks}", i.len_mm as f64 / 1000.0);
    }
    println!(
        "{:?}, Schritt {:.1} mm, Höhe {} mm",
        walk.stats(),
        walk.max_step,
        walk.max_height
    );
    walk.assert_clean();

    // Er liegt beim Start im Bett.
    let first = &walk.edges[0];
    let bed = first.start_slot.map(|s| c.slot_name(s)).unwrap();
    assert!(bed.starts_with("a_flat_5_bed"), "{bed}");
    // Orte in dieser Reihenfolge, andere dürfen dazwischen liegen.
    let mut places = walk.edges.iter().map(|e| c.key(e.to));
    for wanted in [
        "a_flat_5_living",
        "a_flat_5_bath",
        "a_flat_5_living",
        "a_stairs_2",
        "a_stairs_1",
        "a_stairs_0",
        "sidewalk_a",
        "main_street_west",
        "sidewalk_d",
        "bakehouse",
        "bakery_shop",
    ] {
        assert!(places.any(|p| p == wanted), "{wanted} fehlt im Weg");
    }
    // Ofen und Theke sind Ziele, der Körper kommt an ihnen an (`observe`
    // prüft dann Punkt und Blickrichtung).
    for wanted in ["bakery_oven_", "bakery_counter_"] {
        let ends = walk.edges.iter().filter_map(|e| Some((e, e.end_slot?)));
        let arrived = ends
            .filter(|(_, s)| c.slot(*s).object_key.starts_with(wanted))
            .count();
        assert!(arrived > 0, "kein Weg zu {wanted}*");
    }
    // Treppen und Slots kamen vor.
    assert!(walk.fixed[0] > 0 && walk.fixed[1] > 0, "{:?}", walk.fixed);
}

/// Abnahme 2: das Tempo der wirklich gegangenen Kanten, mit Slots an
/// den Enden. Schneller als 3,6 m/s wird geklemmt, der Verzug bleibt klein.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn tempo_im_lauf() {
    let walk = three_days();
    walk.assert_clean();
    for days in [1, 3] {
        let end = SimTime::at(days, 0, 0);
        let edges = || walk.edges.iter().filter(|e| e.depart < end);
        println!("Tempo über {days} Tag(e), ungeklemmt, min / median / max m/s:");
        for (kind, name) in KINDS {
            let n = edges().filter(|e| e.kind == kind).count();
            if n > 0 {
                let of_kind = edges().filter(|e| e.kind == kind);
                let [min, median, max] = min_median_max(of_kind.map(EdgeWalk::speed));
                println!("{name}: {n} Kanten, {min:.2} / {median:.2} / {max:.2}");
            }
        }
        let clamped: Vec<_> = edges().filter(|e| e.clamped()).collect();
        let late = clamped.iter().filter(|e| e.lag() > 0).count();
        let (lag, early) = clamped
            .iter()
            .fold((0, 0), |m, e| (m.0.max(e.lag()), m.1.max(e.early())));
        println!(
            "geklemmt {}: {late} zu schnell (Verzug ≤ {lag}), {} zu langsam (≤ {early} zu früh)",
            clamped.len(),
            clamped.len() - late
        );
        let inner = || walk.inner.iter().filter(|i| i.depart < end);
        let [min, median, max] = min_median_max(inner().map(|i| i.len_mm as f64 / 1000.0));
        println!(
            "Innenwege {}: {min:.2} / {median:.2} / {max:.2} m",
            inner().count()
        );
        let idle = || walk.idle.iter().filter(|i| i.depart < end);
        let [min, median, max] = min_median_max(idle().map(|i| i.len_mm as f64 / 1000.0));
        println!(
            "Untätig zum Ruhepunkt {}: {min:.2} / {median:.2} / {max:.2} m",
            idle().count()
        );
    }
    let mut edges: Vec<&EdgeWalk> = walk.edges.iter().collect();
    edges.sort_by(|a, b| a.speed().total_cmp(&b.speed()));
    println!("Zeit | Kante | Ticks | Ticks Körper | m | m/s | Start | Ende | Agent");
    edges.iter().take(8).copied().for_each(print_edge);
    println!("…");
    edges.iter().rev().take(24).copied().for_each(print_edge);
    // Innenwege, die länger dauern als das, wofür der Körper sie geht.
    let mut short: BTreeMap<String, u64> = BTreeMap::new();
    for i in &walk.inner {
        let next = (walk.events_of(i.agent)).find(|e| e.at > i.depart && e.doing != i.doing);
        if let (Doing::Interact { interaction, .. }, Some(next)) = (&i.doing, next)
            && next.at < i.arrive
        {
            *short.entry(interaction.clone()).or_default() += 1;
        }
    }
    println!("Innenwege länger als ihre Interaktion: {short:?}");
    println!(
        "Segmente {}, feste Stücke {:?} (Treppe, Slot, zurück aufs Netz), ersetzt {}, \
         abgebrochen {}, an Warteplätzen {} Ticks, Schritt {:.1} mm, Höhe {} mm",
        walk.segments,
        walk.fixed,
        walk.replaced,
        walk.cut,
        walk.queue_ticks,
        walk.max_step,
        walk.max_height
    );
    println!(
        "Untätig am Slot höchstens {} Tick(s); Paar-Ticks auf demselben Punkt {}, näher als \
         {NEAR_MM} mm:",
        walk.max_idle_at_slot, walk.same_point
    );
    for ([a, b], n) in &walk.near {
        println!("{a} | {b} | {n}");
    }
    walk.print_resting();
    let stats = walk.stats();
    println!("Vor einer Tür abgewiesen: {}", stats.turned_away);
    // Ungestört hat jeder nach einem Abbruch gleich eine neue Aufgabe.
    assert_eq!(stats.sent_home, 0);
    assert!(!walk.idle.is_empty(), "kein Untätiger verlässt seinen Slot");
    assert_eq!(stats.edges, walk.edges.len() as u64);
    assert_eq!(stats.inner, walk.inner.len() as u64);
    let clamped = || walk.edges.iter().filter(|e| e.clamped());
    assert_eq!(stats.clamped, clamped().count() as u64);
    let lag = clamped().map(EdgeWalk::lag).max().unwrap_or(0);
    assert_eq!(stats.max_lag_ticks, lag);
    // Nur Kanten mit einem Slot am Ende oder Anfang werden geklemmt.
    for e in clamped() {
        assert!(e.start_slot.or(e.end_slot).is_some(), "{}", e.name());
    }
}

/// Abnahme 3: Orte und Ankunftsticks sind in jedem Tick gleich LOD 2, der
/// Hash ohne Körper an jedem Tagesende auch (`Walk::step`). Der Körper kommt
/// auf jeder Kante ohne Klemme genau mit der Simulation an.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn ankunft_wie_lod2() {
    let walk = three_days();
    walk.assert_clean();
    let (mut exact, mut open) = (0, 0);
    // Wer am Ende des Laufs noch unterwegs ist, zählt nicht.
    let ended = |e: &&EdgeWalk| e.arrive < walk.sim.now();
    for e in walk.edges.iter().filter(|e| !e.clamped()).filter(ended) {
        // Wo der Agent bei der Ankunft ist: in `to`, außer nach einem Abbruch.
        let arrived = walk
            .events_of(e.agent)
            .any(|v| v.at == e.arrive && v.place == e.to);
        match arrived {
            true => exact += 1,
            false => open += 1,
        }
    }
    println!("Körper mit der Simulation angekommen: {exact}, abgebrochen: {open}");
    assert!(exact > 0);
    assert!(
        open <= walk.cut,
        "{open} Kanten ohne Ankunft, {} Abbrüche",
        walk.cut
    );
}

/// Abnahme 5b: Mit Navigation, aber ohne LOD 0 bleibt jeder Tages-Hash
/// gleich.
#[test]
fn nav_ohne_lod0_gleich() {
    let (mut plain, mut nav) = (city().world(), city().world_with_nav());
    for day in 1..=3 {
        let end = SimTime::at(day, 0, 0);
        plain.run_until(end, true);
        nav.run_until(end, true);
        assert_eq!(nav.state_hash(), plain.state_hash(), "Tag {day}");
    }
    assert_eq!(nav.schedule_runs(), plain.schedule_runs());
    assert_eq!(nav.nav_stats(), NavStats::default());
}

/// Abnahme 5c: Ein Lauf mit Ereignissprung zu Zeiten mitten in Bewegungen ist
/// gleich dem Einzelschritt. Solange ein Agent in LOD 0 ist, läuft jeder Tick.
#[test]
fn sprung_gleich_einzelschritt() {
    let start = SimTime::at(1, 3, 30);
    let (mut jump, id) = Walk::single(BAKER, start);
    let (mut single, _) = Walk::single(BAKER, start);
    let runs = jump.sim.schedule_runs();
    let hour = (SimTime::at(1, 4, 0).ticks()..SimTime::at(1, 5, 0).ticks()).step_by(7);
    // Im Dev-Profil reicht der Morgen.
    let end = match cfg!(debug_assertions) {
        true => SimTime::at(1, 6, 0),
        false => SimTime::at(2, 0, 0),
    };
    let mut moving = 0;
    for target in hour.map(SimTime).chain([end]) {
        jump.sim.run_until(target, true);
        while single.sim.now() < target {
            single.sim.step();
        }
        moving += u64::from(jump.sim.body(id).unwrap().leg.is_some());
        assert_eq!(jump.sim.body(id), single.sim.body(id), "{target:?}");
        assert_eq!(jump.sim.state_hash(), single.sim.state_hash(), "{target:?}");
    }
    assert!(moving > 10, "nur {moving} Zielzeiten in Bewegung");
    assert_eq!(jump.sim.schedule_runs() - runs, end - start);
}

/// Wechselt der Bäcker den Ofen, geht sein Körper im Nenntempo hinüber,
/// während die Interaktion schon läuft. Von selbst wechselt er selten; hier
/// fällt immer der Ofen aus, an dem er gerade backt, und vor der Öffnung sind
/// die Theken gesperrt. Der zweite Bäcker fehlt, damit der andere Ofen frei
/// ist. Er backt also mehrmals, jedes Mal am anderen Ofen.
#[test]
fn innenweg_backstube() {
    let c = city();
    let ovens = ["bakery_oven_1", "bakery_oven_2"];
    let (mut walk, id) = Walk::single(BAKER, SimTime::at(1, 3, 15));
    let baker = |&a: &AgentId| component!(walk.sim, a, Role).is_some_and(|r| r.role_id == "baker");
    let bakers: Vec<AgentId> = all_agents(&walk.sim).into_iter().filter(baker).collect();
    for other in bakers.into_iter().filter(|&b| b != id) {
        assert!(walk.sim.despawn_agent(other));
    }
    for counter in ["bakery_counter_1", "bakery_counter_2"] {
        let counter = object_id("mini", counter);
        assert!(walk.sim.set_object_flag(counter, "broken", true));
    }
    while walk.sim.now() < SimTime::at(1, 6, 45) {
        walk.step();
        let slot = walk.sim.body(id).unwrap().at_slot;
        let at = slot.map_or("", |s| c.slot(s).object_key.as_str());
        // Erst, wenn er wirklich backt: Fällt der Ofen schon bei der Ankunft aus, bricht das Backen
        // ab, und für die nächsten zwei Stunden wählt er es nicht mehr.
        let bakes = matches!(doing(&walk.sim, id), Doing::Interact { .. });
        if bakes && ovens.contains(&at) {
            for oven in ovens {
                let oven_id = object_id("mini", oven);
                walk.sim.set_object_flag(oven_id, "broken", oven == at);
            }
        }
    }
    walk.assert_clean();
    let changes: Vec<&InnerWalk> = walk
        .inner
        .iter()
        .filter(|i| c.key(i.place) == "bakehouse" && c.slot_name(i.end_slot).contains("oven"))
        .collect();
    println!("{} Wege von Ofen zu Ofen", changes.len());
    assert!(!changes.is_empty(), "kein Weg von Ofen zu Ofen");
    for i in changes {
        assert_eq!(i.arrive - i.depart, (i.len_mm * 16).div_ceil(1000).max(1));
        // Beginn der Interaktion und Aufbruch fallen zusammen.
        let begun = walk.events_of(id).find(|e| e.at == i.depart).unwrap();
        let Doing::Interact { slot, .. } = &begun.doing else {
            panic!("{begun:?}");
        };
        assert_eq!(*slot, Some(i.end_slot));
    }
}

/// Fehlt der Mitakteur noch, geht der Körper schon beim Warten zum Slot;
/// der spätere gemeinsame Beginn löst keinen zweiten Weg aus.
#[test]
fn joint_im_raum() {
    let mut sim = city().world_with_nav();
    sim.run_until(SimTime::at(0, 7, 0), true);
    let mut walk = Walk::new(sim);
    let mut open = all_agents(&walk.sim);
    while walk.sim.now() < SimTime::at(0, 8, 0) {
        open.retain(|&id| walk.raise(id) == Err(LodError::Travelling));
        walk.step();
    }
    walk.assert_clean();
    let waiting: Vec<&InnerWalk> = (walk.inner.iter())
        .filter(|i| matches!(i.doing, Doing::Await { .. }))
        .collect();
    assert!(!waiting.is_empty(), "niemand wartet auf einen Mitakteur");
    let mut joined = 0;
    for i in waiting {
        let mut later = walk.events_of(i.agent).filter(|e| e.at > i.depart);
        let Some(start) = later.next() else { continue };
        let Doing::Interact { slot, .. } = &start.doing else {
            continue;
        };
        assert_eq!(*slot, Some(i.end_slot), "{start:?}");
        let end = later.next().map_or(walk.sim.now(), |e| e.at);
        let during = |t: SimTime| t > i.depart && t < end;
        let second = walk.inner.iter().filter(|k| k.agent == i.agent);
        assert_eq!(second.filter(|k| during(k.depart)).count(), 0, "{i:?}");
        joined += 1;
    }
    assert!(joined > 0, "kein gemeinsamer Beginn");
}

/// Beide Verkäufer der Bäckerei sind am Montagmorgen fort, die Schlange
/// wächst. Eine Kundin rückt von Platz 3 über 2 und 1 an die Theke, jeder
/// Schritt als Innenweg ohne Sprung.
#[test]
fn schlange_baeckerei() {
    let c = city();
    let mut sim = c.world_with_nav();
    sim.run_until(SimTime::at(0, 7, 39), true);
    for name in [BAKER, "Tobias Becker"] {
        let id = resident(&sim, name);
        let home = c.place("a_flat_5_bedroom");
        assert!(sim.park_agent_for_test(id, home, SimTime::at(0, 7, 50)));
    }
    // Wer frei und Hunger hat, stellt sich an und bleibt auch stehen. So hängt die Schlange nicht daran, wer
    // an diesem Morgen zufällig kommt.
    for id in all_agents(&sim) {
        let role = component!(sim, id, Role).map(|r| r.role_id.as_str());
        if role.is_some_and(|r| ["retiree", "unemployed"].contains(&r)) {
            assert!(sim.set_need_for_test(id, "hunger", 20.0));
        }
    }
    let mut walk = Walk::new(sim);
    let mut open = all_agents(&walk.sim);
    while walk.sim.now() < SimTime::at(0, 8, 10) {
        open.retain(|&id| walk.raise(id) == Err(LodError::Travelling));
        walk.step();
    }
    walk.assert_clean();
    let mut stops: BTreeMap<AgentId, Vec<String>> = BTreeMap::new();
    for i in &walk.inner {
        stops
            .entry(i.agent)
            .or_default()
            .push(c.slot_name(i.end_slot));
    }
    let queue = ["w3", "w2", "w1"].map(|w| format!("bakery_queue_1/{w}"));
    let advanced = stops.values().any(|s| {
        s.windows(4)
            .any(|s| s[..3] == queue && s[3].starts_with("bakery_counter_"))
    });
    assert!(
        advanced,
        "niemand rückt von w3 bis zur Theke vor: {stops:#?}"
    );
    assert!(walk.queue_ticks > 0);
}

/// Wird der Zielort gesperrt, während der Körper schon hinter dem Portal ist,
/// geht er über das Portal zurück: kein Sprung, kein Abgleich.
#[test]
fn eintritt_verweigert() {
    let c = city();
    let (mut walk, id) = Walk::single(BAKER, SimTime::at(1, 3, 15));
    let bakehouse = c.place("bakehouse");
    let door = c
        .geo
        .portal_between(c.place("sidewalk_d"), bakehouse)
        .unwrap();
    let inside = c.geo.place(bakehouse).unwrap().tile;
    // Bis der Körper auf dem Weg in die Backstube hinter der Tür ist.
    while walk.sim.body(id).unwrap().tile != Some(inside) {
        assert!(walk.sim.now() < SimTime::at(1, 6, 0), "kommt nicht an");
        walk.step();
    }
    let (next, arrival) = edge_of(&walk.sim, id).unwrap();
    assert_eq!(next, bakehouse);
    assert!(place_of(&walk.sim, id) != bakehouse && walk.sim.now() < arrival);
    walk.sim.set_place_locked(bakehouse, true);
    let before = walk.edges.len();
    walk.run_to(arrival + 10 * SimTime::TICKS_PER_MINUTE);
    assert_ne!(place_of(&walk.sim, id), bakehouse);
    walk.assert_clean();
    let back = walk.edges.get(before).expect("kein Weg nach der Sperre");
    print_edge(back);
    // Der erste Weg danach beginnt in der Backstube und führt durch die Tür.
    let at_door = walk.passed.iter().any(|&(t, p)| {
        t >= back.depart && t <= back.arrive && dist(p, door.points[0].point_mm) <= MAX_STEP_MM
    });
    assert!(at_door, "Rückweg nicht durch die Tür");
}

/// Issue #158, Abnahme [H]: Alle in LOD 0, und immer wieder ist der Ort zu, zu dem
/// gerade jemand unterwegs ist. Wer abgewiesen wird, solange sein Körper noch vor
/// der Tür ist, kommt nie über ihre Wandlinie: Er bleibt davor stehen und geht
/// von dort weiter. Der Ablauf bleibt der von LOD 2.
#[test]
fn abgewiesen_bleibt_draussen() {
    let c = city();
    let start = SimTime::at(1, 5, 0);
    let mut walk = Walk::new(c.world_with_nav());
    walk.sim.run_until(start, true);
    let mut twin = c.world();
    twin.run_until(start, true);
    walk.twin = Some(twin);
    walk.max_lag = city_sim::LATE_TICKS;
    let mut open = all_agents(&walk.sim);
    let mut locked: BTreeSet<PlaceId> = BTreeSet::new();
    // Wer wo abgewiesen wird und wie nah er der Tür danach kam.
    let mut refused: BTreeMap<AgentId, (PlaceId, PlaceId, [f64; 2])> = BTreeMap::new();
    // Kleinster Abstand, Abstand zu Beginn, Tür.
    let mut gaps: Vec<(f64, f64, String)> = Vec::new();
    let gap = |sim: &SimWorld, id: AgentId, from, next| {
        let door = c.geo.portal_between(from, next).unwrap().points[0].point_mm;
        dist(sim.body(id).unwrap().pos_mm, door)
    };
    // Wer im Tick der Sperre gerade über die Schwelle trat, und wie viele Ticks
    // jemand vor einer Tür stand.
    let (mut slipped, mut waits) = (0, BTreeMap::new());
    while walk.sim.now() < SimTime::at(1, 14, 0) {
        let t = walk.sim.now();
        open.retain(|&id| walk.raise(id) == Err(LodError::Travelling));
        // Teilerfremd zu 48. Jede zweite Runde ist alles offen.
        if t.is_aligned(601) {
            let next: BTreeSet<PlaceId> = match locked.is_empty() {
                false => BTreeSet::new(),
                true => all_agents(&walk.sim)
                    .into_iter()
                    .filter_map(|id| Some(edge_of(&walk.sim, id)?.0))
                    .collect(),
            };
            for (places, on) in [(&locked, false), (&next, true)] {
                for &place in places {
                    for sim in [&mut walk.sim, walk.twin.as_mut().unwrap()] {
                        sim.set_place_locked(place, on);
                    }
                }
            }
            locked = next;
        }
        let ids: Vec<AgentId> = walk.tracks.keys().copied().collect();
        for &id in &ids {
            if let Some((from, next)) = walk.sim.refused_door(id) {
                let at = gap(&walk.sim, id, from, next);
                refused.entry(id).or_insert((from, next, [at; 2]));
                if walk.sim.body(id).unwrap().leg.is_none() {
                    *waits.entry((id, edge_of(&walk.sim, id))).or_insert(0) += 1;
                }
            }
        }
        walk.step();
        for &id in &ids {
            let Some(case) = refused.get_mut(&id) else {
                continue;
            };
            let (from, next, _) = *case;
            let body = walk.sim.body(id).unwrap();
            let at = gap(&walk.sim, id, from, next);
            let inside = body.tile == c.geo.place(next).map(|p| p.tile);
            if inside && t.is_aligned(601) && at <= MAX_STEP_MM {
                slipped += 1;
                refused.remove(&id);
                continue;
            }
            case.2[0] = case.2[0].min(at);
            let still = edge_of(&walk.sim, id).is_some_and(|(to, _)| to == next)
                && place_of(&walk.sim, id) == from;
            if still && walk.sim.refused_door(id).is_none() {
                // Die Tür ging auf, bevor er ankam. Darin ist er noch nicht.
                assert!(!inside);
                refused.remove(&id);
            } else if !still {
                let (from, next, [least, first]) = refused.remove(&id).unwrap();
                assert_eq!(body.tile, c.geo.place(from).map(|p| p.tile));
                assert_eq!(place_of(&walk.sim, id), from);
                gaps.push((least, first, format!("{} → {}", c.key(from), c.key(next))));
            }
        }
    }
    walk.assert_clean();
    let lod2 = walk.twin.as_mut().unwrap().state_hash();
    assert_eq!(walk.sim.state_hash_masked(), lod2);
    let at_door = gaps.iter().filter(|g| g.0 < 600.0).count();
    let doors: BTreeSet<&String> = gaps.iter().map(|g| &g.2).collect();
    println!(
        "{} abgewiesen an {} Türen, {at_door} standen davor, {slipped} gerade noch hinein",
        gaps.len(),
        doors.len()
    );
    let per_second = f64::from(TimeScale::X1.ticks_per_real_second().unwrap());
    let [min, median, max] = min_median_max(waits.values().map(|&n| f64::from(n) / per_second));
    println!("Sie warten {min:.1} / {median:.1} / {max:.1} s bei 1×");
    assert_eq!(walk.stats().turned_away, waits.len() as u64);
    assert!(at_door > 20 && doors.len() > 10, "{at_door}: {doors:?}");
    // Wer noch weiter weg war, als die Tür zuging, hält so, dass die Kapsel (0,28 m)
    // die Zarge (0,11 m) nicht berührt. Näher hält er auf der Stelle.
    let early: Vec<f64> = (gaps.iter().filter(|g| g.1 >= 600.0))
        .map(|g| g.0)
        .collect();
    let nearest = early.iter().copied().fold(f64::MAX, f64::min);
    assert!(early.len() > 15 && nearest > 280.0 + 110.0, "{early:?}");
}

/// Alle paar Minuten bricht jeder ab, der unterwegs ist, und hat dann nichts zu
/// tun (Issue #121). Wo er auch steht, in einer Tür, auf der Treppe oder schon im
/// nächsten Ort: Er geht binnen 48 Ticks los und auf dem Netz zu einem Ruhepunkt
/// in seinem Ort, dann rührt er sich nicht mehr. Der Ablauf bleibt der von LOD 2.
#[test]
fn gestrandet_geht_heim() {
    let c = city();
    let start = SimTime::at(1, 5, 0);
    let mut walk = Walk::new(c.world_with_nav());
    walk.sim.run_until(start, true);
    let mut twin = c.world();
    twin.run_until(start, true);
    walk.twin = Some(twin);
    walk.max_lag = city_sim::LATE_TICKS;
    let mut open = all_agents(&walk.sim);
    // Lang genug für jeden Heimweg, und je Bewohner verschieden, damit es ihn an
    // immer anderen Stellen seiner Kante trifft.
    let pause = |id: AgentId| 1_300 + u64::from(id.raw() % 7) * 97;
    while walk.sim.now() < SimTime::at(1, 11, 0) {
        let t = walk.sim.now();
        open.retain(|&id| walk.raise(id) == Err(LodError::Travelling));
        // Teilerfremd zu 48: Es trifft jede Stelle zwischen zwei Prüfungen.
        if t.is_aligned(601) {
            let ids: Vec<AgentId> = walk.tracks.keys().copied().collect();
            for id in ids {
                if edge_of(&walk.sim, id).is_some() {
                    for sim in [&mut walk.sim, walk.twin.as_mut().unwrap()] {
                        assert!(sim.strand_agent_for_test(id, t + pause(id)));
                    }
                }
            }
        }
        walk.step();
    }
    walk.assert_clean();
    let lod2 = walk.twin.as_mut().unwrap().state_hash();
    assert_eq!(walk.sim.state_hash_masked(), lod2);
    let count = |f: &dyn Fn(&Stranded) -> bool| walk.stranded.iter().filter(|s| f(s)).count();
    let abroad = count(&|s| s.tile != c.geo.place(s.place).map(|p| p.tile));
    let off_net = count(&|s| !c.views.values().any(|v| v.is_walkable_point(s.pos)));
    let on_stairs = count(&|s| {
        let floor = c.geo.places.iter().find(|p| Some(p.tile) == s.tile);
        floor.is_some_and(|p| s.pos[1] > p.floor_mm + 100)
    });
    println!(
        "{} gestrandet: in einem anderen Ort {abroad}, auf der Treppe {on_stairs}, neben dem Netz \
         {off_net}; {} gehen heim",
        walk.stranded.len(),
        walk.stats().sent_home
    );
    assert!(abroad > 0 && on_stairs > 0 && off_net > 0);
    assert!(walk.stats().sent_home > 20, "{:?}", walk.stats());
    // Kein Pendeln: Zwischen zwei Heimwegen liegt immer eine neue Aufgabe.
    let mut last: BTreeMap<AgentId, SimTime> = BTreeMap::new();
    for i in walk.idle_walks(Why::Stranded) {
        if let Some(before) = last.insert(i.agent, i.depart) {
            let mut since = walk.events_of(i.agent).filter(|e| e.at > before);
            assert!(since.any(|e| e.at < i.depart && e.doing != Doing::Idle));
        }
    }
}

/// Treppen auf und ab, auch in den Keller: jeder Punkt jeder Treppenkante
/// liegt auf dem Netz bzw. auf der Rampe. Dazu geht der Bäcker am Abend
/// wirklich aus dem Keller hinauf und später nach Hause in den zweiten
/// Stock.
#[test]
fn treppe_aufwaerts() {
    let c = city();
    let mut sim = c.world_with_nav();
    let until = SimTime::at(0, 20, 0);
    sim.run_until(SimTime(until.ticks() - 1), true);
    let id = resident(&sim, BAKER);
    assert!(sim.park_agent_for_test(id, c.place("a_cellar"), until));
    let mut walk = Walk::new(sim);
    walk.raise(id).unwrap();
    let mut edges = 0;
    for &((from, to), _) in &c.geo.pair_portal {
        if c.geo.portal_between(from, to).unwrap().kind != EdgeKind::Stairs {
            continue;
        }
        edges += 1;
        let (leg, fallbacks, displaced) = (walk.sim)
            .leg_path_for_test(id, from, to, LegEnd::Standpoint, 173)
            .unwrap();
        assert_eq!((fallbacks, displaced), (0, 0));
        walk.check_leg(id, leg.depart, &leg, None);
        for t in leg.depart.ticks()..=leg.arrive.ticks() {
            let mut at = walk.look(id);
            at.pos = leg.position(SimTime(t));
            walk.check_position(id, SimTime(t), &at, Some(&leg));
        }
    }
    assert!(edges > 0 && walk.fixed[0] == 2 * edges, "{:?}", walk.fixed);
    walk.run_to(until + 40 * SimTime::TICKS_PER_MINUTE);
    walk.assert_clean();
    println!("{edges} Treppenkanten, Höhe {} mm", walk.max_height);
    walk.edges.iter().for_each(print_edge);
    let went: Vec<&str> = walk.edges.iter().map(|e| c.key(e.to)).collect();
    let up = ["a_stairs_0", "a_stairs_1", "a_stairs_2"];
    assert_eq!(went.first(), Some(&up[0]), "nicht aus dem Keller");
    assert!(went.windows(3).any(|w| w == up), "{went:?}");
}

/// Mit der Tram fährt der Körper nicht, er steht bei der Ankunft am
/// Standpunkt. `Walk::observe` prüft jede Fahrt; hier kommt eine vor, hin und
/// zurück.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn tramfahrt() {
    let c = city();
    let walk = three_days();
    walk.assert_clean();
    let stop = c.place("tram_stop");
    let away = walk.rides.iter().filter(|r| r.2 == stop).count();
    let back = walk.rides.iter().filter(|r| r.3 == stop).count();
    println!("Tramfahrten {away} hin, {back} zurück");
    assert!(away > 0 && back > 0);
    // Nach der Rückkehr geht es zu Fuß weiter.
    let (at, id, ..) = *walk.rides.iter().find(|r| r.3 == stop).unwrap();
    let next = walk.edges.iter().find(|e| e.agent == id && e.depart >= at);
    assert_eq!(next.unwrap().from, stop);
}

/// Ein Tag, an dem der Fokus jede Spielminute weiterzieht, durch alle Häuser
/// und Außenorte (Issue #120). Wer unterwegs aufgestuft wird, beginnt neben
/// dem Punkt, an dem ihn die Ansicht zeigte, und geht begehbar weiter; in Ruhe
/// beginnt er am Slot oder Standpunkt. Orte und Ankünfte bleiben die von LOD 2.
///
/// Vorläufige Grenze (Frage an Peter): waagerecht in mindestens 99 % der Fälle
/// unter 1 m, nie über 1,5 m.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn aufgestuft_unterwegs() {
    let c = city();
    let places = c.world();
    let places = places.world().resource::<PlaceIndex>();
    // Ein Ort je Haus und jeder Außenort.
    let mut houses: BTreeSet<&str> = BTreeSet::new();
    let stops: Vec<Intent> = (c.geo.places.iter())
        .filter(|p| match &places.meta(p.place).unwrap().building_id {
            Some(building) => houses.insert(building),
            None => true,
        })
        .map(|p| {
            let [x0, z0, x1, z1] = p.rect_mm;
            let middle = [x0.midpoint(x1), p.floor_mm, z0.midpoint(z1)];
            Intent::SetFocus {
                position: mm_to_world(middle),
            }
        })
        .collect();
    println!("{} Häuser, {} Fokusorte", houses.len(), stops.len());

    let start = SimTime::at(1, 0, 0);
    let mut walk = Walk::new(c.world_with_nav());
    walk.sim.run_until(start, true);
    let mut twin = c.world();
    twin.run_until(start, true);
    walk.twin = Some(twin);
    walk.assigned = true;
    walk.max_lag = MAX_LAG_EN_ROUTE_TICKS;
    let mut stops = stops.iter().cycle();
    while walk.sim.now() < SimTime::at(2, 0, 0) {
        if walk.sim.now().is_aligned(SimTime::TICKS_PER_MINUTE) {
            walk.push(stops.next().unwrap().clone());
        }
        walk.step();
    }

    let (nav, lod) = (walk.stats(), walk.sim.lod_stats());
    println!("{nav:?}\n{lod:?}");
    let [resting, en_route, arriving] = walk.raised;
    println!("aufgestuft: {resting} in Ruhe, {en_route} unterwegs, davon {arriving} bei Ankunft");
    walk.offsets.sort_by(|a, b| b.0.total_cmp(&a.0));
    let near = walk.offsets.iter().filter(|o| o.0 < 1_000.0).count();
    let [_, median, _] = min_median_max(walk.offsets.iter().map(|o| o.0));
    println!(
        "Abstand zur Linie der Ansicht: {near} von {} unter 1 m, Median {median:.0} mm, größte:",
        walk.offsets.len()
    );
    for (offset, id, from, to) in walk.offsets.iter().take(5) {
        println!("{offset:.0} mm {} → {} {id:?}", c.key(*from), c.key(*to));
    }
    let mut lags: Vec<&EdgeWalk> = walk.edges.iter().filter(|e| e.lag() > 0).collect();
    lags.sort_by_key(|e| std::cmp::Reverse(e.lag()));
    println!("{} Kanten mit Verzug, größte:", lags.len());
    for e in lags.iter().take(5) {
        println!("{} Ticks: {}", e.lag(), e.name());
    }
    walk.assert_clean();
    assert_eq!(lod.promotions, resting + en_route);
    assert_eq!(lod.promoted_en_route, en_route);
    assert_eq!(lod.demotions, walk.dropped);
    assert!(resting > 0 && en_route > 0 && walk.dropped > 0);
    assert!(near * 100 >= walk.offsets.len() * 99);
    let worst = walk.offsets[0].0;
    assert!(worst <= 1_500.0, "{worst:.0} mm");
    // Der Zähler der Simulation misst dasselbe (Ankünfte zählt nur er).
    assert!(
        lod.max_promote_offset_mm as f64 >= worst - 3.0,
        "{worst:.0}"
    );
    assert!(lod.max_promote_offset_mm <= 1_500);
}

/// Wo Untätige warten dürfen, für jeden Bewohner an jedem Ort: Die Punkte der
/// Simulation sind genau die, die auch der Beobachter gelten lässt. Neben einem
/// besetzten Standpunkt ist immer einer frei.
#[test]
fn ruhepunkte_ueberall() {
    let c = city();
    let sim = c.world_with_nav();
    let (mut all, mut fewest) = (0, usize::MAX);
    for place in &c.geo.places {
        for id in all_agents(&sim) {
            let (home, what) = (c.standpoint(id, place.place), c.key(place.place));
            let found = sim.rest_points_for_test(id, place.place).unwrap();
            // Der Weg dorthin ist gerade. Das Netz knickt ihn an manchen Ecken
            // auch, wo die Sichtlinie frei wäre; solche Punkte entfallen.
            let direct = |p: [i32; 3]| {
                let (mesh, ends) = (&c.meshes[&place.tile], [home, p].map(mm_to_world));
                let path = GridBackend.find_path(mesh, ends[0], ends[1], &c.geo.agent);
                path.is_some_and(|path| path.points.len() == 2)
            };
            let on_mesh = side_points(home).map(|p| c.nearest(place.tile, p));
            let allowed = on_mesh.filter(|&p| c.is_rest_point(place.place, home, p) && direct(p));
            let expected: BTreeSet<[i32; 3]> = allowed.chain([home]).collect();
            assert_eq!(found[0], home);
            assert_eq!(BTreeSet::from_iter(found.clone()), expected, "{id} {what}");
            assert_eq!(found.len(), expected.len());
            let free = found.iter().filter(|&&p| dist(home, p) >= REST_GAP_MM);
            fewest = fewest.min(free.count());
            all += found.len();
        }
    }
    println!("{all} Ruhepunkte, mindestens {fewest} neben einem besetzten Standpunkt frei");
    assert!(fewest > 0);
}

/// Alle Bewohner untätig am selben Ort: Wer Platz findet, weicht aus, dann
/// rührt sich keiner mehr. Der Ablauf bleibt der von LOD 2. Dazu die
/// Rechenzeit der Ticks, in denen Untätige prüfen (nur Ausgabe).
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn voller_raum() {
    let c = city();
    for room in ["a_flat_1_bath", "b_stairs_0", "main_street", "a_cellar"] {
        let place = c.geo.places.iter().find(|p| c.key(p.place) == room);
        let place = place.unwrap().place;
        let run = |full: bool| {
            let mut sim = c.world_with_nav();
            sim.run_until(SimTime::at(0, 3, 0), true);
            for id in all_agents(&sim) {
                sim.park_agent_for_test(id, place, SimTime::at(0, 6, 0));
                if full {
                    sim.set_full_for_test(id).unwrap();
                }
            }
            let mut checks = Vec::new();
            let mut sidesteps = Vec::new();
            while sim.now() < SimTime::at(0, 4, 0) {
                let check = sim.now().is_aligned(MAX_CLOSE_TICKS);
                let start = Instant::now();
                sim.step();
                if check {
                    checks.push(start.elapsed());
                    sidesteps.push(sim.nav_stats().sidesteps);
                }
            }
            if full {
                let moved = sidesteps[sidesteps.len() - 1];
                checks.sort_unstable();
                println!(
                    "{room}: {moved} von {} weichen aus, {} Suchen vergeblich, Prüftick p50 {:?}, \
                     max {:?}",
                    all_agents(&sim).len(),
                    sim.nav_stats().crowded,
                    checks[checks.len() / 2],
                    checks[checks.len() - 1]
                );
                // Die erste Runde genügt; wer dann nichts fand, findet nie etwas.
                assert_eq!(sidesteps[1], moved, "{room}");
            }
            let hash = sim.state_hash_masked();
            sim.run_until(SimTime::at(0, 12, 0), true);
            (hash, sim.state_hash_masked())
        };
        assert_eq!(run(true), run(false), "{room}");
    }
}

/// Rechenzeit (nur Ausgabe): ein Agent drei Tage und alle Bewohner einen Tag
/// in LOD 0, dazu derselbe Tag in LOD 2 mit Einzelschritten.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn lod0_perf() {
    let c = city();
    let start = Instant::now();
    let mut sim = c.world();
    let built = start.elapsed();
    let start = Instant::now();
    sim.set_nav(Arc::new(GridBackend), c.geo.clone()).unwrap();
    println!("Welt {built:?}, set_nav {:?}", start.elapsed());
    for (what, full, days) in [
        ("LOD 2, jeder Tick", 0, 1),
        ("ein Agent in LOD 0", 1, 3),
        ("alle in LOD 0", usize::MAX, 1),
    ] {
        let mut sim = c.world_with_nav();
        for id in all_agents(&sim).into_iter().take(full) {
            sim.set_full_for_test(id).unwrap();
        }
        let mut ticks = Vec::new();
        while sim.now() < SimTime::at(days, 0, 0) {
            let start = Instant::now();
            sim.step();
            ticks.push(start.elapsed());
        }
        let total: Duration = ticks.iter().sum();
        ticks.sort_unstable();
        let at = |q: usize| ticks[(ticks.len() - 1) * q / 1000];
        println!(
            "{what}, {days} Tag(e): {total:.2?}, Tick p50 {:?}, p99,9 {:?}, max {:?}, {} Wege",
            at(500),
            at(999),
            at(1000),
            sim.nav_stats().edges + sim.nav_stats().inner + sim.nav_stats().idle
        );
    }
    let sim = c.world_with_nav();
    let id = all_agents(&sim)[0];
    let start = Instant::now();
    for &((from, to), _) in &c.geo.pair_portal {
        sim.leg_path_for_test(id, from, to, LegEnd::Standpoint, 100)
            .unwrap();
    }
    let edges = c.geo.pair_portal.len() as u32;
    println!("Wegbau je Kante im Mittel {:?}", start.elapsed() / edges);
}

/// Auf jeder Treppenkante hält der Körper in jedem Tick Abstand zu den Wänden um
/// die Treppen und geht durch keine hindurch.
#[test]
fn treppe_abstand_zu_waenden() {
    /// Etwas kleiner als der Radius im Netz (0,3 m), weil Wegpunkte irgendwo in
    /// ihrer Zelle liegen (Notiz 0036).
    const MIN_GAP_MM: f64 = 250.0;
    let c = city();
    let (gb, _) = city_graybox::furnish_registry(&c.registry, DISTRICT).unwrap();
    let walls = gb.boxes.iter().filter(|b| b.kind == BoxKind::StairWall);
    let walls: Vec<_> = walls.collect();
    let mut sim = c.world_with_nav();
    let id = resident(&sim, BAKER);
    sim.set_full_for_test(id).unwrap();
    let (mut edges, mut closest) = (0, f64::MAX);
    for &((from, to), _) in &c.geo.pair_portal {
        if c.geo.portal_between(from, to).unwrap().kind != EdgeKind::Stairs {
            continue;
        }
        edges += 1;
        let (leg, ..) = sim
            .leg_path_for_test(id, from, to, LegEnd::Standpoint, 173)
            .unwrap();
        for t in leg.depart.ticks()..=leg.arrive.ticks() {
            let p = leg.position(SimTime(t));
            for w in &walls {
                if w.max_mm[1] <= p[1] || w.min_mm[1] >= p[1] + 1_800 {
                    continue;
                }
                let off = |k: usize| f64::from((w.min_mm[k] - p[k]).max(p[k] - w.max_mm[k]).max(0));
                let gap = off(0).hypot(off(2));
                let way = format!("{} → {}", c.key(from), c.key(to));
                assert!(
                    gap >= MIN_GAP_MM,
                    "{way}: {p:?} nur {gap:.0} mm neben {w:?}"
                );
                closest = closest.min(gap);
            }
        }
    }
    assert_eq!(edges, 14, "sieben Treppen hin und zurück");
    println!("kleinster Abstand zu einer Treppenwand {closest:.0} mm");
}
