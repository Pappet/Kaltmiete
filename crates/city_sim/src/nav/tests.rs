use super::*;
use crate::ai::{KnownPlaces, Location, agent_access};
use crate::body::MAX_MM_PER_TICK;
use crate::events::{EventKind, SimEvent, deliver_event_for_test};
use crate::execution::{
    AbortReason, BeginOutcome, TaskChoice, abort_for_test, begin_task, schedule_wake,
};
use crate::objects::{ActiveInteraction, ObjectState};
use crate::queues::settle_queues;
use crate::scheduler::{LodLevel, SimLod};
use crate::tasks::{Binding, OBJECT_BINDING};
use crate::test_support::*;
use crate::world::SimWorld;
use city_nav::geometry::{NavGeoTile, NavPoint, NavSlotPose};
use city_nav::{AgentShape, EdgeKind, NavBuildInput, NavSettings};

const ID: AgentId = AgentId(1);
const BED: [i32; 4] = [0, 0, 1_200, 2_000];
/// Tür Wohnraum ↔ Bad.
const BATH_DOOR: [i32; 3] = [4_000, 0, 2_000];
/// Tür Wohnraum ↔ Straße.
const HOME_DOOR: [i32; 3] = [2_000, 0, 4_000];
/// Tür Bäckerei ↔ Straße.
const SHOP_DOOR: [i32; 3] = [8_000, 0, 4_000];
const BED_SLOT: u32 = 0;
const COUNTER_SLOT: u32 = 1;
/// Warteplatz `w1`; `w2` bis `w6` folgen.
const W1: u32 = 3;
const BAKER: AgentId = AgentId(100);
const HANDOVER: &str = "counter.handover";
const STAND_IN_LINE: &str = "test.stand_in_line";
const SERVE: &str = "test.serve_counter";

/// Anstehen an der Theke und Bedienen, beide nie Kandidaten der Aktionswahl.
const TASKS: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.stand_in_line",
            inputs: ["shop"],
            advertises: { "hunger": 40 },
            allowed_in: ["eat"],
            steps: [ SubTask(task: "shop.queue_at_counter", pass: { "shop": "$shop" }) ],
            max_duration: Hours(3),
        ),
        Task(
            id: "test.serve_counter",
            inputs: ["counter"],
            advertises: { "duty": 40 },
            allowed_in: ["eat"],
            steps: [
                Interact(id: "counter.handover", at: "$counter"),
                Interact(id: "counter.handover", at: "$counter"),
                Interact(id: "counter.handover", at: "$counter"),
            ],
            max_duration: Minutes(120),
        ),
    ],
)
"#;

fn tile(place: PlaceId) -> TileId {
    TileId(place.raw())
}

struct Places {
    living: PlaceId,
    bath: PlaceId,
    bakery: PlaceId,
    street: PlaceId,
}

fn places(sim: &SimWorld) -> Places {
    Places {
        living: place(sim, "apt_1_living"),
        bath: place(sim, "apt_1_bath"),
        bakery: place(sim, "bakery_floor"),
        street: place(sim, "street_main"),
    }
}

fn portal(
    index: usize,
    kind: EdgeKind,
    (a, b): (PlaceId, PlaceId),
    points: &[(Option<PlaceId>, [i32; 3])],
) -> NavPortal {
    NavPortal {
        portal: index,
        kind,
        a,
        b,
        points: points
            .iter()
            .map(|&(p, point_mm)| NavPoint {
                tile: p.map(tile),
                point_mm,
            })
            .collect(),
    }
}

/// Geometrie des Testviertels von Hand: vier Orte, drei Türen, ein Bett im
/// Wohnraum (Slot in der Bettmitte, Zugang rechts daneben) und eine Theke in
/// der Bäckerei.
fn geometry(p: &Places) -> NavGeometry {
    let settings = NavSettings::default();
    let rects = [
        (p.living, [0, 0, 4_000, 4_000]),
        (p.bath, [4_000, 0, 6_000, 4_000]),
        (p.bakery, [6_000, 0, 10_000, 4_000]),
        (p.street, [0, 4_000, 10_000, 7_000]),
    ];
    let mut nav_places: Vec<NavPlace> = rects
        .into_iter()
        .map(|(place, rect_mm)| NavPlace {
            place,
            tile: tile(place),
            rect_mm,
            floor: 0,
            floor_mm: 0,
            blocked_mm: Vec::new(),
        })
        .collect();
    nav_places.sort_by_key(|p| p.place);
    let door = |index, a, b, at| {
        portal(
            index,
            EdgeKind::Door,
            (a, b),
            &[(Some(a), at), (Some(b), at)],
        )
    };
    let portals = vec![
        door(0, p.living, p.bath, BATH_DOOR),
        door(1, p.living, p.street, HOME_DOOR),
        door(2, p.bakery, p.street, SHOP_DOOR),
    ];
    let mut pair_portal: Vec<_> = portals
        .iter()
        .flat_map(|q| [((q.a, q.b), q.portal), ((q.b, q.a), q.portal)])
        .collect();
    pair_portal.sort_unstable();
    let slot = |key: &str, slot: &str, place, point_mm, yaw_cdeg, access: [i32; 2]| NavSlot {
        district: "ai_test".into(),
        object_key: key.into(),
        slot: slot.into(),
        place,
        point_mm,
        yaw_cdeg,
        access_mm: vec![access],
        pose: NavSlotPose::Stand,
    };
    let bakery_slot = |key, name: &str, [x, y, z]: [i32; 3], access| {
        slot(key, name, p.bakery, [x, y, z], 18_000, access)
    };
    let mut slots = vec![
        slot(
            "bed",
            "sleep",
            p.living,
            [600, 0, 1_000],
            9_000,
            [1_300, 1_000],
        ),
        bakery_slot("counter", "customer", [7_000, 0, 1_000], [7_000, 1_500]),
        bakery_slot("counter", "staff", [7_000, 0, 200], [7_500, 200]),
    ];
    // Warteschlange: `w1` vorn, je 0,5 m Abstand.
    slots.extend((1..=6).map(|i| {
        let z = 500 * i;
        bakery_slot("queue", &format!("w{i}"), [8_500, 0, z], [8_500, z])
    }));
    NavGeometry {
        agent: AgentShape {
            radius: settings.agent_radius,
            height: settings.agent_height,
        },
        settings,
        tiles: nav_places
            .iter()
            .map(|p| NavGeoTile {
                tile: p.tile,
                place: p.place,
                input: NavBuildInput::default(),
            })
            .collect(),
        places: nav_places,
        portals,
        pair_portal,
        slots,
    }
}

/// Agent ohne Tagesplan im Wohnraum, Montag 07:30, Bäckerei offen. Er wählt
/// bis zum Abend nichts selbst.
fn fixture(
    backend: StraightBackend,
    change: impl FnOnce(&mut NavGeometry, &Places),
) -> (SimWorld, Entity, Places) {
    let mut reg = registry();
    reg.load_tasks_str(TASKS).unwrap();
    let mut sim = SimWorld::new(3, &reg);
    sim.run_until(SimTime::at(0, 7, 30), true);
    let p = places(&sim);
    for (key, ty, at) in [
        ("bed", "bed", p.living),
        ("counter", "bakery_counter", p.bakery),
        ("queue", "queue", p.bakery),
    ] {
        sim.spawn_object(object_id("ai_test", key), ty, at).unwrap();
    }
    let entity = sim.spawn_agent(ID);
    let mut known = home_known(&sim);
    known.remember(p.bakery);
    sim.place_agent(entity, p.living, known);
    set_needs(&mut sim, entity, &[]);
    quiet(&mut sim, ID, entity);
    let mut geo = geometry(&p);
    change(&mut geo, &p);
    sim.set_nav(Arc::new(backend), geo).unwrap();
    (sim, entity, p)
}

fn walker() -> (SimWorld, Entity, Places) {
    let backend = StraightBackend {
        blocked: vec![BED],
        ..Default::default()
    };
    let (mut sim, entity, p) = fixture(backend, |_, _| ());
    sim.set_full_for_test(ID).unwrap();
    (sim, entity, p)
}

fn quiet(sim: &mut SimWorld, id: AgentId, entity: Entity) {
    schedule_wake(sim.world_mut(), id, entity, SimTime::at(0, 23, 0));
}

/// Beginnt `interaction` am Objekt `key` als Ein-Schritt-Task.
fn begin(sim: &mut SimWorld, entity: Entity, interaction: &str, key: &str) -> BeginOutcome {
    let object = Binding::Object(object_id("ai_test", key));
    begin_task_as(sim, (ID, entity), interaction, OBJECT_BINDING, object)
}

/// Beginnt den Task `task` mit einem Binding und schließt die Schlangen ab,
/// wie es `settle_queues` am Tickende täte.
fn begin_task_as(
    sim: &mut SimWorld,
    (id, entity): (AgentId, Entity),
    task: &str,
    name: &str,
    binding: Binding,
) -> BeginOutcome {
    let access = agent_access(sim.world(), entity);
    let choice = TaskChoice {
        task_id: task.into(),
        bindings: BTreeMap::from([(name.to_owned(), binding)]),
        first_target: None,
    };
    let outcome = begin_task(sim.world_mut(), id, entity, choice, &access);
    settle_queues(sim.world_mut());
    outcome
}

/// Geht zum Frühstück in die Bäckerei; liefert die erste Ankunft.
fn go_to_counter(sim: &mut SimWorld, entity: Entity) -> SimTime {
    match begin(sim, entity, TEST_BREAKFAST, "counter") {
        BeginOutcome::Travelling { leg_arrival, .. } => leg_arrival,
        _ => panic!("geht nicht los"),
    }
}

fn body(sim: &SimWorld) -> Body {
    sim.body(ID).expect("Körper").clone()
}

fn location(sim: &SimWorld, entity: Entity) -> PlaceId {
    sim.world().get::<Location>(entity).unwrap().place
}

fn len_mm(a: [i32; 3], b: [i32; 3]) -> u64 {
    LegPath::new(SimTime(0), 1, vec![a, b], vec![None], None, None).total_mm()
}

/// Läuft bis `until` und prüft in jedem Tick: Der Körper springt nicht.
fn step_smoothly(sim: &mut SimWorld, until: impl Fn(&SimWorld) -> bool) {
    let limit = sim.now() + SimTime::TICKS_PER_HOUR;
    let mut last = body(sim).pos_mm;
    while !until(sim) {
        assert!(sim.now() < limit, "Ende bleibt aus");
        sim.step();
        let pos = body(sim).pos_mm;
        // Je Achse rundet die Lage um weniger als 1 mm.
        assert!(
            len_mm(last, pos) <= MAX_MM_PER_TICK + 2,
            "Sprung {last:?} → {pos:?} in {:?}",
            sim.now()
        );
        last = pos;
    }
}

/// Baut den nächsten Weg des Körpers, ohne ihn einzusetzen.
fn plan(sim: &SimWorld, body: &Body, from: PlaceId, to: PlaceId, end: LegEnd) -> Built {
    let nav = sim.world().resource::<Nav>();
    nav.build_leg(ID, body, (from, to), end, sim.now(), |_| 100)
        .expect("Kante mit Körperweg")
}

/// Issue #119: Der Körper geht jede Kante in der Zeit der Simulation, über die
/// Türen bis zum Slot, und nimmt dort dessen Blickrichtung an. Er verändert
/// die Simulation nicht (maskierter Hash).
#[test]
fn walks_with_the_simulation_to_the_slot() {
    let run = |full: bool| {
        let backend = StraightBackend {
            blocked: vec![BED],
            ..Default::default()
        };
        let (mut sim, entity, p) = fixture(backend, |_, _| ());
        if full {
            sim.set_full_for_test(ID).unwrap();
        }
        let first = go_to_counter(&mut sim, entity);
        if full {
            let leg = body(&sim).leg.unwrap();
            assert_eq!((leg.depart, leg.arrive), (sim.now(), first));
            assert!(leg.points_mm.contains(&HOME_DOOR));
            step_smoothly(&mut sim, |s| {
                s.world().get::<ActiveInteraction>(entity).is_some()
            });
            assert_eq!(location(&sim, entity), p.bakery);
            let at = body(&sim);
            assert_eq!(at.pos_mm, [7_000, 0, 1_000]);
            assert_eq!((at.yaw_cdeg, at.at_slot), (18_000, Some(COUNTER_SLOT)));
            assert_eq!((at.tile, at.leg), (Some(tile(p.bakery)), None));
            let stats = sim.nav_stats();
            assert_eq!((stats.edges, stats.fallbacks, stats.resyncs), (2, 0, 0));
        }
        sim.run_until(SimTime::at(0, 9, 0), true);
        sim.state_hash_masked()
    };
    assert_eq!(run(true), run(false));
}

/// T9 (5), Q7: Abbruch in der zweiten Hälfte der Tür. Der Körper bleibt
/// stehen; der nächste Weg beginnt dort und führt durch die Tür zurück.
#[test]
fn start_am_koerper() {
    let (mut sim, entity, p) = walker();
    go_to_counter(&mut sim, entity);
    let street = Some(tile(p.street));
    step_smoothly(&mut sim, |s| body(s).tile == street);
    assert_eq!(location(&sim, entity), p.living);
    abort_for_test(sim.world_mut(), entity, AbortReason::Interrupted);
    let stopped = body(&sim);
    assert_eq!((stopped.leg.as_ref(), stopped.tile), (None, street));
    quiet(&mut sim, ID, entity);
    sim.step();
    assert_eq!(body(&sim), stopped);

    // Ins Bad: zurück durch die Haustür, dann durch die Badtür.
    let leg = plan(&sim, &stopped, p.living, p.bath, LegEnd::Standpoint);
    assert!(leg.resync.is_none() && leg.fallbacks == 0);
    let points = &leg.leg.points_mm;
    let at = |q| points.iter().position(|&x| x == q).unwrap();
    assert_eq!(points[0], stopped.pos_mm);
    assert!(at(HOME_DOOR) < at(BATH_DOOR));

    // Weiter zur Straße: direkt, nicht noch einmal durch die Tür.
    let leg = plan(&sim, &stopped, p.living, p.street, LegEnd::Standpoint);
    assert!(leg.resync.is_none() && !leg.leg.points_mm.contains(&HOME_DOOR));
    go_to_counter(&mut sim, entity);
    assert_eq!(body(&sim).leg.unwrap().points_mm[0], stopped.pos_mm);
    step_smoothly(&mut sim, |s| body(s).at_slot == Some(COUNTER_SLOT));
    assert_eq!(sim.nav_stats().resyncs, 0);
}

/// T1, T9 (3): Ein Ereignis unterbricht den Schlaf. `at_slot` bleibt; die
/// nächste Kante beginnt mit der geraden Strecke zum Zugangspunkt, weil die
/// Bettmitte nicht begehbar ist.
#[test]
fn abbruch_am_slot() {
    let backend = StraightBackend {
        blocked: vec![BED],
        ..Default::default()
    };
    let (mut sim, entity, p) = fixture(backend, |_, _| ());
    set_needs(&mut sim, entity, &[("energy", 5.0)]);
    let outcome = begin(&mut sim, entity, "bed.sleep", "bed");
    assert!(matches!(outcome, BeginOutcome::Interacting { .. }));
    sim.set_full_for_test(ID).unwrap();
    assert_eq!(body(&sim).pos_mm, [600, 0, 1_000]);
    assert_eq!(body(&sim).yaw_cdeg, 9_000);
    sim.step();

    let event = SimEvent {
        kind: EventKind::CustomerWaiting,
        priority: 255,
        raised_at: sim.now(),
        object: object_id("ai_test", "counter"),
        interaction: TEST_BREAKFAST.into(),
        slot: "customer".into(),
    };
    deliver_event_for_test(sim.world_mut(), ID, event, None);
    assert!(sim.world().get::<CurrentTask>(entity).is_none());
    assert_eq!(body(&sim).at_slot, Some(BED_SLOT));

    set_needs(&mut sim, entity, &[]);
    go_to_counter(&mut sim, entity);
    let now = body(&sim);
    assert_eq!(now.at_slot, None);
    let leg = now.leg.unwrap();
    assert_eq!(leg.points_mm[..2], [[600, 0, 1_000], [1_300, 0, 1_000]]);
    assert_eq!(leg.tiles[..2], [None, Some(tile(p.living))]);
    let stats = sim.nav_stats();
    assert_eq!((stats.fallbacks, stats.resyncs), (0, 0));
}

/// T6, T9: Der Slot ist bei Ankunft belegt, der Task bricht im Tick der
/// Ankunft ab. Der Körper steht trotzdem am Ende seines Wegs, und der nächste
/// beginnt dort ohne Ersatzstrecke.
#[test]
fn fehlstart_am_ziel() {
    let (mut sim, entity, p) = walker();
    go_to_counter(&mut sim, entity);
    let counter =
        sim.world().resource::<crate::objects::ObjectIndex>().0[&object_id("ai_test", "counter")];
    sim.world_mut()
        .get_mut::<ObjectState>(counter)
        .unwrap()
        .occupied_slots
        .insert("customer".into(), AgentId(99));
    step_smoothly(&mut sim, |s| s.world().get::<CurrentTask>(entity).is_none());
    assert_eq!(location(&sim, entity), p.bakery);
    let at = body(&sim);
    assert_eq!(at.pos_mm, [7_000, 0, 1_000]);
    assert_eq!((at.at_slot, at.leg.as_ref()), (Some(COUNTER_SLOT), None));

    let next = plan(&sim, &at, p.bakery, p.street, LegEnd::Standpoint);
    assert_eq!(next.leg.points_mm[1], [7_000, 0, 1_500]);
    assert!(next.fallbacks == 0 && next.resync.is_none());
    assert_eq!(sim.nav_stats().fallbacks, 0);
}

/// Treppe statt der Tür zum Bad: Antritt, Lauf 2 oben, Lochkante, Austritt.
const STAIRS: [[i32; 3]; 4] = [
    [2_000, 0, 1_000],
    [3_000, 2_636, 1_000],
    [3_600, 3_000, 1_000],
    [4_050, 3_000, 1_000],
];

fn with_stairs(geo: &mut NavGeometry, p: &Places) {
    let [a, b, c, d] = STAIRS;
    geo.portals[0] = portal(
        0,
        EdgeKind::Stairs,
        (p.living, p.bath),
        &[
            (Some(p.living), a),
            (Some(p.living), b),
            (None, c),
            (Some(p.bath), d),
        ],
    );
}

/// Treppe in beide Richtungen: Auf dem oberen Teil gibt es kein Netz, die
/// Kachel wechselt am Austritt.
#[test]
fn treppe_auf_und_ab() {
    let (sim, _, p) = fixture(StraightBackend::default(), with_stairs);
    let (low, up) = (Some(tile(p.living)), Some(tile(p.bath)));
    let start = Body::standing([1_000, 0, 1_000], 0, low);
    let built = plan(&sim, &start, p.living, p.bath, LegEnd::Standpoint);
    assert_eq!(built.leg.points_mm[1..5], STAIRS);
    assert_eq!(built.leg.tiles, [low, low, None, None, up]);

    let start = Body::standing([5_000, 3_000, 1_000], 0, up);
    let built = plan(&sim, &start, p.bath, p.living, LegEnd::Standpoint);
    let mut down = STAIRS;
    down.reverse();
    assert_eq!(built.leg.points_mm[1..5], down);
    assert_eq!(built.leg.tiles, [up, None, None, low, low]);
    assert_eq!(built.fallbacks, 0);
}

/// T9 (4): Abbruch mitten auf einem festen Stück. Der nächste Weg führt erst
/// gerade zum nächsten begehbaren Punkt der zuletzt durchlaufenen Kachel.
#[test]
fn abbruch_auf_festem_stueck() {
    // Lochkante der Treppe und Bett sind nicht begehbar.
    let backend = StraightBackend {
        blocked: vec![BED, [3_000, 500, 4_000, 1_500]],
        ..Default::default()
    };
    let (sim, _, p) = fixture(backend, with_stairs);
    let low = Some(tile(p.living));
    let interrupted = |body: Body, to: PlaceId, end| {
        let leg = plan(&sim, &body, p.living, to, end).leg;
        // Tick auf der ersten Hälfte des ersten festen Stücks nach dem Netz.
        let fixed = leg.tiles.iter().position(Option::is_none).unwrap();
        let middle = (leg.cum_len_mm[fixed] + leg.cum_len_mm[fixed + 1]) / 2;
        let ticks = middle * (leg.arrive - leg.depart) / leg.total_mm();
        let mut body = body;
        let at = leg.depart + ticks;
        body.start_leg(leg);
        body.settle_body(at, |_| None);
        body.leg = None;
        body
    };

    let start = Body::standing([1_000, 0, 3_000], 0, low);
    // Auf der Treppe, zwischen Lauf 2 oben und Lochkante.
    let on_stairs = interrupted(start.clone(), p.bath, LegEnd::Standpoint);
    assert_eq!((on_stairs.tile, on_stairs.at_slot), (low, None));
    assert!((3_001..3_600).contains(&on_stairs.pos_mm[0]));
    let next = plan(&sim, &on_stairs, p.living, p.street, LegEnd::Standpoint);
    assert_eq!(next.leg.tiles[..2], [None, low]);
    assert_eq!(next.leg.points_mm[1][0], 3_000);
    assert!(next.fallbacks == 0 && next.resync.is_none());

    // Halb im Bett.
    let in_bed = interrupted(start, p.living, LegEnd::Slot(BED_SLOT));
    assert_eq!((in_bed.tile, in_bed.at_slot), (low, None));
    assert!((601..1_200).contains(&in_bed.pos_mm[0]));
    let next = plan(&sim, &in_bed, p.living, p.street, LegEnd::Standpoint);
    assert_eq!(next.leg.tiles[..2], [None, low]);
    assert_eq!(next.leg.points_mm[1], [1_200, 0, 1_000]);
    assert!(next.fallbacks == 0 && next.resync.is_none());
}

/// T9 (5): Steht der Körper weder am Ort der Simulation noch daneben, wird er
/// gezählt umgesetzt.
#[test]
fn abgleich_zaehlt() {
    let (mut sim, entity, p) = walker();
    // Der Ort springt auf die Straße, der Körper steht im Bad: kein Portal.
    let bath = Body::standing([5_000, 0, 1_000], 0, Some(tile(p.bath)));
    sim.world_mut()
        .entity_mut(entity)
        .insert((Location { place: p.street }, bath));
    go_to_counter(&mut sim, entity);
    assert_eq!(sim.nav_stats().resyncs, 1);
    let nav = sim.world().resource::<Nav>();
    let at = nav.standpoint(ID, nav.geometry.place(p.street).unwrap());
    let leg = body(&sim).leg.unwrap();
    assert_eq!(leg.points_mm[0], at);
    assert_eq!(leg.tiles[0], Some(tile(p.street)));
}

/// T9 (6): Findet das Backend keinen Weg, geht der Körper gerade; das zählt.
#[test]
fn unerreichbar_ersatz() {
    let backend = StraightBackend {
        // Zugangspunkt der Theke.
        cut_off: vec![[6_500, 1_200, 7_500, 1_800]],
        ..Default::default()
    };
    let (mut sim, entity, _) = fixture(backend, |_, _| ());
    sim.set_full_for_test(ID).unwrap();
    go_to_counter(&mut sim, entity);
    step_smoothly(&mut sim, |s| body(s).at_slot == Some(COUNTER_SLOT));
    let stats = sim.nav_stats();
    assert_eq!((stats.fallbacks, stats.resyncs), (1, 0));
}

/// T8: Ein Umweg, den die Kantenzeit nicht kennt. Der Körper hält das
/// Höchsttempo und kommt später an, die Simulation wartet nicht auf ihn. Die
/// Folgekante beginnt am Körper und führt erst zu Ende durch die alte Tür.
#[test]
fn klemme_haelt_das_hoechsttempo() {
    let far = [2_000, 0, 20_000];
    let (mut sim, entity, p) = fixture(StraightBackend::default(), |geo, p| {
        geo.portals[1] = portal(
            1,
            EdgeKind::Door,
            (p.living, p.street),
            &[(Some(p.living), far), (Some(p.street), far)],
        );
    });
    sim.set_full_for_test(ID).unwrap();
    let leg_arrival = go_to_counter(&mut sim, entity);
    let leg = body(&sim).leg.unwrap();
    assert!(leg.arrive > leg_arrival);
    assert!(leg.total_mm() <= (leg.arrive - leg.depart) * MAX_MM_PER_TICK);
    let stats = sim.nav_stats();
    assert_eq!((stats.clamped, stats.clamped_with_next), (1, 1));
    assert_eq!(stats.max_lag_ticks, leg.arrive - leg_arrival);

    step_smoothly(&mut sim, |s| location(s, entity) == p.street);
    assert_eq!(sim.now(), leg_arrival + 1);
    let next = body(&sim);
    assert_eq!(next.tile, Some(tile(p.living)));
    assert!(next.leg.unwrap().points_mm.contains(&far));
    step_smoothly(&mut sim, |s| body(s).at_slot == Some(COUNTER_SLOT));
    assert_eq!(sim.nav_stats().resyncs, 0);
}

/// T17: Eine Kante ohne Übergabepunkte (Tram) hat keinen Körperweg. Der
/// Körper bleibt stehen und ist bei der Ankunft am Standpunkt.
#[test]
fn kante_ohne_koerperweg() {
    let (mut sim, entity, p) = fixture(StraightBackend::default(), |geo, p| {
        geo.portals[2].points.clear();
        geo.pair_portal
            .retain(|&(pair, _)| pair != (p.street, p.bakery));
    });
    sim.set_full_for_test(ID).unwrap();
    go_to_counter(&mut sim, entity);
    step_smoothly(&mut sim, |s| location(s, entity) == p.street);
    let waiting = body(&sim);
    assert_eq!(
        (waiting.leg.as_ref(), waiting.tile),
        (None, Some(tile(p.street)))
    );
    while location(&sim, entity) != p.bakery {
        assert_eq!(body(&sim), waiting);
        sim.step();
    }
    assert_eq!(body(&sim).tile, Some(tile(p.bakery)));
    let stats = sim.nav_stats();
    assert_eq!((stats.resyncs, stats.fallbacks, stats.edges), (0, 0, 1));
}

/// T17: Parken setzt den Körper mit um.
#[test]
fn parken_setzt_den_koerper() {
    let (mut sim, entity, p) = walker();
    go_to_counter(&mut sim, entity);
    sim.step();
    assert!(sim.park_agent_for_test(ID, p.bath, SimTime::at(0, 9, 0)));
    let at = body(&sim);
    assert_eq!(
        (at.tile, at.leg, at.at_slot),
        (Some(tile(p.bath)), None, None)
    );
    assert_eq!(sim.nav_stats().resyncs, 0);
}

/// T5: Der Zähler steigt nur beim Wechsel und fällt mit dem Agenten. Solange
/// er nicht 0 ist, springt `run_until` nicht.
#[test]
fn full_count() {
    let (mut sim, _, _) = walker();
    let count = |sim: &SimWorld| sim.world().resource::<FullCount>().0;
    sim.set_full_for_test(ID).unwrap();
    assert_eq!(count(&sim), 1);
    let (from, runs) = (sim.now(), sim.schedule_runs());
    sim.run_until(from + 500, true);
    assert_eq!(sim.now(), from + 500);
    assert_eq!(sim.schedule_runs() - runs, 500);

    assert!(sim.despawn_agent(ID));
    assert_eq!(count(&sim), 0);
    let runs = sim.schedule_runs();
    sim.run_until(from + 1_000, true);
    assert!(sim.schedule_runs() - runs < 50);
}

/// T5: Mit Körper ist jeder Tick ein Ereignis, sonst der nächste Termin. Der
/// Lauf mit und ohne Sprung ist gleich, auch mitten auf dem Weg.
#[test]
fn next_event_tick() {
    let backend = StraightBackend::default();
    let (mut sim, _, _) = fixture(backend, |_, _| ());
    let now = sim.now();
    // 07:30 ist ein periodischer Takt; danach kommt lange keiner.
    assert!(sim.next_event_tick(now + 1) > now + 1);
    sim.set_full_for_test(ID).unwrap();
    assert_eq!(sim.next_event_tick(now + 1), now + 1);

    let run = |fast_path| {
        let (mut sim, entity, _) = walker();
        go_to_counter(&mut sim, entity);
        let mut hashes = Vec::new();
        for _ in 0..40 {
            let until = sim.now() + 7;
            sim.run_until(until, fast_path);
            hashes.push(sim.state_hash());
        }
        hashes
    };
    assert_eq!(run(true), run(false));
}

/// T12: Ohne Navigation, ohne Kachel und unterwegs verweigert der Haken.
#[test]
fn full_needs_nav() {
    let mut sim = busy_world(3, false);
    assert_eq!(sim.set_full_for_test(ID), Err(LodError::NoNav));

    let (mut sim, entity, p) = fixture(StraightBackend::default(), |geo, p| {
        geo.places.retain(|q| q.place != p.bath);
    });
    let unknown = AgentId(77);
    assert_eq!(
        sim.set_full_for_test(unknown),
        Err(LodError::UnknownAgent(unknown))
    );
    sim.place_agent(entity, p.bath, KnownPlaces::default());
    assert_eq!(sim.set_full_for_test(ID), Err(LodError::NoTile));
    sim.place_agent(entity, p.living, home_known(&sim));
    go_to_counter(&mut sim, entity);
    assert_eq!(sim.set_full_for_test(ID), Err(LodError::Travelling));
    assert!(sim.body(ID).is_none());
    let level = |sim: &SimWorld| sim.world().get::<SimLod>(entity).unwrap().level;
    assert_eq!(level(&sim), LodLevel::Abstract);
    assert_eq!(sim.world().resource::<FullCount>().0, 0);
}

/// R5 und Austausch: Außerhalb des verlustfreien Bereichs und mit Körpern in
/// der Welt lehnt `set_nav` ab.
#[test]
fn set_nav_checks() {
    let (mut sim, _, p) = walker();
    let backend = || Arc::new(StraightBackend::default());
    let result = sim.set_nav(backend(), geometry(&p));
    assert!(matches!(result, Err(NavSetupError::BodiesPresent)));
    sim.despawn_agent(ID);
    let mut geo = geometry(&p);
    geo.slots[0].point_mm[0] = MAX_COORD_MM + 1;
    let result = sim.set_nav(backend(), geo);
    assert!(matches!(result, Err(NavSetupError::OutOfRange { .. })));
    assert!(sim.set_nav(backend(), geometry(&p)).is_ok());
}

/// T7, Q3: Slot im selben Raum. Die Interaktion beginnt sofort, der Körper
/// geht mit Nenntempo hin. Steht er schon dort, gibt es keinen neuen Weg.
#[test]
fn innenweg_zum_slot() {
    let (mut sim, entity, p) = walker();
    set_needs(&mut sim, entity, &[("energy", 5.0)]);
    let from = body(&sim).pos_mm;
    let outcome = begin(&mut sim, entity, "bed.sleep", "bed");
    assert!(matches!(outcome, BeginOutcome::Interacting { .. }));
    let leg = body(&sim).leg.unwrap();
    assert_eq!(leg.points_mm, [from, [1_300, 0, 1_000], [600, 0, 1_000]]);
    assert_eq!(leg.tiles, [Some(tile(p.living)), None]);
    assert_eq!(leg.depart, sim.now());
    let ticks = (leg.total_mm() * 16).div_ceil(1_000);
    assert_eq!(leg.arrive, leg.depart + ticks);
    step_smoothly(&mut sim, |s| body(s).leg.is_none());
    assert_eq!(sim.now(), leg.arrive + 1);
    assert_eq!(body(&sim).at_slot, Some(BED_SLOT));

    abort_for_test(sim.world_mut(), entity, AbortReason::Interrupted);
    let outcome = begin(&mut sim, entity, "bed.sleep", "bed");
    assert!(matches!(outcome, BeginOutcome::Interacting { .. }));
    let at = body(&sim);
    assert_eq!((at.leg, at.at_slot), (None, Some(BED_SLOT)));
    let stats = sim.nav_stats();
    assert_eq!((stats.inner, stats.cut_short), (1, 0));
    assert_eq!((stats.fallbacks, stats.resyncs), (0, 0));
}

fn spawn_baker(sim: &mut SimWorld, bakery: PlaceId) -> Entity {
    let baker = spawn_role_agent(sim, BAKER.raw(), "baker", Some(bakery), bakery);
    set_needs(sim, baker, &[]);
    off_duty(sim, baker);
    quiet(sim, BAKER, baker);
    baker
}

/// T7: Beim Warten auf den Mitakteur geht der Körper schon zum Slot. Kommt
/// dieser, beginnt die Interaktion ohne neuen Weg.
#[test]
fn warten_auf_mitakteur() {
    let (mut sim, entity, p) = fixture(StraightBackend::default(), |_, _| ());
    let baker = spawn_baker(&mut sim, p.bakery);
    let known = home_known(&sim);
    sim.place_agent(entity, p.bakery, known);
    sim.set_full_for_test(ID).unwrap();
    let outcome = begin(&mut sim, entity, HANDOVER, "counter");
    assert!(matches!(outcome, BeginOutcome::AwaitingPartners { .. }));
    let leg = body(&sim).leg.unwrap();
    assert_eq!(leg.end_slot, Some(COUNTER_SLOT));
    sim.step();
    sim.step();

    let counter = Binding::Object(object_id("ai_test", "counter"));
    let baker = (BAKER, baker);
    let outcome = begin_task_as(&mut sim, baker, HANDOVER, OBJECT_BINDING, counter);
    assert!(matches!(outcome, BeginOutcome::Interacting { .. }));
    assert!(sim.world().get::<ActiveInteraction>(entity).is_some());
    assert_eq!(body(&sim).leg, Some(leg));
    assert_eq!(sim.nav_stats().inner, 1);
}

/// T18, Q9: Zwei stehen an, der Agent in LOD 0 kommt dazu. Seine letzte Kante
/// endet am dritten Warteplatz; er rückt mit der Schlange vor und geht
/// zuletzt an die Theke, ohne Sprung.
#[test]
fn schlange_rueckt_vor() {
    let (mut sim, entity, p) = fixture(StraightBackend::default(), |_, _| ());
    let baker = spawn_baker(&mut sim, p.bakery);
    sim.set_full_for_test(ID).unwrap();
    let shop = Binding::Place(p.bakery);
    for id in [2, 3].map(AgentId) {
        let other = sim.spawn_agent(id);
        let known = home_known(&sim);
        sim.place_agent(other, p.bakery, known);
        set_needs(&mut sim, other, &[]);
        quiet(&mut sim, id, other);
        let outcome = begin_task_as(&mut sim, (id, other), STAND_IN_LINE, "shop", shop);
        assert!(matches!(outcome, BeginOutcome::Queued { .. }));
    }
    let outcome = begin_task_as(&mut sim, (ID, entity), STAND_IN_LINE, "shop", shop);
    assert!(matches!(outcome, BeginOutcome::Travelling { .. }));
    step_smoothly(&mut sim, |s| location(s, entity) == p.bakery);
    // Schon die Kante endet am Warteplatz: kein Umweg über die Raummitte.
    assert_eq!(body(&sim).at_slot, Some(W1 + 2));
    assert_eq!(sim.nav_stats().inner, 0);

    let counter = Binding::Object(object_id("ai_test", "counter"));
    let _ = begin_task_as(&mut sim, (BAKER, baker), SERVE, "counter", counter);
    let mut stops = Vec::new();
    for slot in [W1 + 2, W1 + 1, W1, COUNTER_SLOT] {
        step_smoothly(&mut sim, |s| body(s).at_slot == Some(slot));
        stops.push(body(&sim).pos_mm);
    }
    assert_eq!(
        stops,
        [
            [8_500, 0, 1_500],
            [8_500, 0, 1_000],
            [8_500, 0, 500],
            [7_000, 0, 1_000]
        ]
    );
    let stats = sim.nav_stats();
    assert_eq!((stats.inner, stats.fallbacks, stats.resyncs), (3, 0, 0));
}
