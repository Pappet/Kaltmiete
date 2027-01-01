use super::*;
use crate::ai::{KnownPlaces, Location, agent_access};
use crate::body::MAX_MM_PER_TICK;
use crate::events::{EventKind, SimEvent, deliver_event_for_test};
use crate::execution::{
    AbortReason, BeginOutcome, TaskChoice, TaskEventKind, abort_for_test, begin_task, schedule_wake,
};
use crate::objects::{ActiveInteraction, InteractionContext, ObjectIndex, ObjectState};
use crate::queues::settle_queues;
use crate::scheduler::{LodLevel, SimLod};
use crate::tasks::{Binding, OBJECT_BINDING};
use crate::test_support::*;
use crate::world::SimWorld;
use city_nav::geometry::{NavGeoTile, NavPoint, NavSlotPose, STANDPOINT_STEP_MM};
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
const WAIT: &str = "test.wait_in_shop";
const LOCKED_OUT: &str = "test.locked_out";

/// Anstehen an der Theke, Bedienen, Warten ohne Slot und ein Weg zur Bäckerei
/// mit offener Kompensation, nie Kandidaten der Aktionswahl.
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
        Task(
            id: "test.wait_in_shop",
            inputs: ["counter"],
            advertises: { "duty": 40 },
            allowed_in: ["eat"],
            steps: [
                Wait(until: ObjectFlag("$counter", "broken", true), timeout: Minutes(60)),
            ],
            max_duration: Minutes(120),
        ),
        Task(
            id: "test.locked_out",
            inputs: ["tap", "shop"],
            advertises: { "hunger": 40 },
            allowed_in: ["eat"],
            steps: [
                Interact(id: "faucet.drink", at: "$tap", compensate: Test("$tap")),
                Interact(id: "test.breakfast", at: "$shop", discharges: ["$tap"]),
            ],
            max_duration: Hours(3),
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
        plan_mm: points.first().map(|&(_, [x, _, z])| [x, z]),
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

fn step_all(sim: &mut SimWorld, ticks: u64) {
    for _ in 0..ticks {
        sim.step();
    }
}

/// Läuft bis `until` und prüft in jedem Tick: Der Körper springt nicht.
fn step_smoothly(sim: &mut SimWorld, mut until: impl FnMut(&SimWorld) -> bool) {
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

/// Abbruch in der zweiten Hälfte der Tür. Der Körper bleibt stehen; der nächste
/// Weg beginnt dort und führt durch die Tür zurück.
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

/// Ein Ereignis unterbricht den Schlaf. `at_slot` bleibt; die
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

/// Der Slot ist bei Ankunft belegt, der Task bricht im Tick der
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

/// Wer nach einem Abbruch auf der Treppe steht und nach oben will, geht
/// weiter hinauf, nicht erst hinunter zum Antritt: ob der Agent noch unten
/// ist oder (abgebrochener Abstieg) noch oben. Nach unten führt der Weg direkt.
#[test]
fn auf_der_treppe_weiter_hinauf() {
    let (sim, _, p) = fixture(StraightBackend::default(), with_stairs);
    let [foot, top, edge, exit] = STAIRS;
    let low = Some(tile(p.living));
    let on_flight = [2_900, 2_400, 1_000];
    let points = |start, from, to| {
        let start = Body::standing(start, 0, low);
        let built = plan(&sim, &start, from, to, LegEnd::Standpoint);
        assert!(built.resync.is_none() && built.fallbacks == 0);
        built.leg.points_mm
    };
    for from in [p.living, p.bath] {
        let up = points(on_flight, from, p.bath);
        assert_eq!(up[..4], [on_flight, top, edge, exit]);
        // Auf dem oberen Stück, zwischen Lauf und Lochkante.
        let up = points([3_300, 2_800, 1_000], from, p.bath);
        assert!(!up.contains(&foot));
    }
    let down = points(on_flight, p.living, p.living);
    assert_eq!(down.len(), 2);
    // Auf ebenem Boden führt der Weg über den Antritt, auch wenn die Zelle
    // etwas höher liegt.
    let flat = [1_000, 80, 1_000];
    assert_eq!(points(flat, p.living, p.bath)[..3], [flat, foot, top]);
}

/// Höher als der Antritt zu stehen heißt noch nicht, auf der Treppe zu sein:
/// Wer von einem hohen Slot kommt oder erst durch einen anderen Ort muss, geht
/// über den Antritt.
#[test]
fn hoch_neben_der_treppe() {
    let (sim, _, p) = fixture(StraightBackend::default(), with_stairs);
    let foot = STAIRS[0];
    let mut on_bed = Body::standing([600, 500, 1_000], 0, Some(tile(p.living)));
    on_bed.at_slot = Some(BED_SLOT);
    let leg = plan(&sim, &on_bed, p.living, p.bath, LegEnd::Standpoint).leg;
    assert_eq!(leg.points_mm[2], foot);

    let outside = Body::standing([2_000, 500, 5_000], 0, Some(tile(p.street)));
    let leg = plan(&sim, &outside, p.living, p.bath, LegEnd::Standpoint).leg;
    assert_eq!(leg.points_mm[1], HOME_DOOR);
    assert!(leg.points_mm.contains(&foot));
}

/// Zwei Zugangspunkte am Bett, der erste ist abgeschnitten: Der Körper kommt
/// und geht über den zweiten.
#[test]
fn zweiter_zugangspunkt() {
    let run = |cut_off: Vec<[i32; 4]>| {
        let backend = StraightBackend {
            blocked: vec![BED],
            cut_off,
        };
        let (sim, _, p) = fixture(backend, |geo, _| {
            geo.slots[BED_SLOT as usize].access_mm = vec![[1_300, 1_000], [600, 2_100]];
        });
        let start = Body::standing([2_000, 0, 2_500], 0, Some(tile(p.living)));
        let to_bed = plan(&sim, &start, p.living, p.living, LegEnd::Slot(BED_SLOT));
        let in_bed = Body {
            at_slot: Some(BED_SLOT),
            ..Body::standing([600, 0, 1_000], 0, start.tile)
        };
        let away = plan(&sim, &in_bed, p.living, p.street, LegEnd::Standpoint);
        assert_eq!((to_bed.fallbacks, away.fallbacks), (0, 0));
        assert_eq!(away.leg.points_mm[2], HOME_DOOR);
        [to_bed.leg.points_mm[1], away.leg.points_mm[1]]
    };
    assert_eq!(run(vec![]), [[1_300, 0, 1_000]; 2]);
    let first = vec![[1_250, 900, 1_350, 1_100]];
    assert_eq!(run(first), [[600, 0, 2_100]; 2]);
}

/// Abbruch mitten auf einem festen Stück. Der nächste Weg führt erst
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

/// Der Körper liegt zwei Orte hinter dem Agenten, etwa nach verweigertem
/// Eintritt und kurzen Kanten danach. Er geht durch die Orte dazwischen, statt
/// zu springen.
#[test]
fn rueckweg_ueber_mehrere_orte() {
    let (mut sim, entity, p) = walker();
    let in_bath = Body::standing([5_000, 0, 1_000], 0, Some(tile(p.bath)));
    // Bad → Wohnraum → Straße → Bäckerei.
    let leg = plan(&sim, &in_bath, p.street, p.bakery, LegEnd::Standpoint);
    assert!(leg.resync.is_none() && leg.fallbacks == 0);
    let points = &leg.leg.points_mm;
    assert_eq!(points[0], in_bath.pos_mm);
    let doors: Vec<_> = [BATH_DOOR, HOME_DOOR, SHOP_DOOR]
        .iter()
        .map(|d| points.iter().position(|q| q == d).unwrap())
        .collect();
    assert!(doors.is_sorted());
    // Liegt das Ziel auf dem Rückweg, endet er dort.
    let leg = plan(&sim, &in_bath, p.street, p.living, LegEnd::Standpoint);
    assert!(leg.resync.is_none() && !leg.leg.points_mm.contains(&HOME_DOOR));

    sim.world_mut()
        .entity_mut(entity)
        .insert((Location { place: p.street }, in_bath));
    go_to_counter(&mut sim, entity);
    step_smoothly(&mut sim, |s| body(s).at_slot == Some(COUNTER_SLOT));
    assert_eq!(sim.nav_stats().resyncs, 0);
}

/// Der Rückweg nimmt die Folge mit den wenigsten Orten, bei gleich vielen die
/// über die kleinere `PlaceId`. Geprüft an einem Ring aus Orten.
#[test]
fn rueckweg_nimmt_die_kuerzeste_folge() {
    let ring = |n: u32| {
        let id = PlaceId;
        let mut geo = geometry(&Places {
            living: id(1),
            bath: id(2),
            bakery: id(3),
            street: id(4),
        });
        let sample = geo.places[0].clone();
        geo.places = (1..=n)
            .map(|i| NavPlace {
                place: id(i),
                tile: tile(id(i)),
                ..sample.clone()
            })
            .collect();
        geo.tiles.clear();
        geo.slots.clear();
        geo.portals = (0..n as usize)
            .map(|i| {
                let (a, b) = (id(i as u32 + 1), id((i as u32 + 1) % n + 1));
                let at = [0, 0, 0];
                let points = [(Some(a), at), (Some(b), at)];
                portal(i, EdgeKind::Door, (a, b), &points)
            })
            .collect();
        let pairs = geo.portals.iter();
        geo.pair_portal = pairs
            .flat_map(|q| [((q.a, q.b), q.portal), ((q.b, q.a), q.portal)])
            .collect();
        geo.pair_portal.sort_unstable();
        Nav::new(Arc::new(StraightBackend::default()), geo).unwrap()
    };
    let route = |nav: &Nav, a, b| -> Vec<u32> {
        let id = PlaceId;
        let places = nav.places_between(id(a), id(b)).unwrap();
        places.iter().map(|p| p.raw()).collect()
    };
    let five = ring(5);
    assert_eq!(route(&five, 1, 3), [1, 2, 3], "nicht über 5 und 4");
    assert_eq!(route(&five, 1, 4), [1, 5, 4], "nicht über 2 und 3");
    assert_eq!(route(&five, 2, 2), [2]);
    let four = ring(4);
    assert_eq!(route(&four, 1, 3), [1, 2, 3], "gleich lang über 4");
    assert_eq!(route(&four, 2, 4), [2, 1, 4], "gleich lang über 3");
}

/// Die Bäckerei schließt, während der Körper schon hinter ihrer Tür ist. Der
/// Agent bleibt auf der Straße und geht danach ins Bett; der Körper kehrt ohne
/// Sprung um.
#[test]
fn verweigerter_eintritt() {
    let (mut sim, entity, p) = walker();
    go_to_counter(&mut sim, entity);
    let bakery = Some(tile(p.bakery));
    step_smoothly(&mut sim, |s| body(s).tile == bakery);
    sim.set_place_locked(p.bakery, true);
    step_smoothly(&mut sim, |s| s.world().get::<CurrentTask>(entity).is_none());
    assert_eq!(location(&sim, entity), p.street);
    assert_eq!(body(&sim).tile, bakery);
    set_needs(&mut sim, entity, &[("energy", 5.0)]);
    let outcome = begin(&mut sim, entity, "bed.sleep", "bed");
    assert!(matches!(outcome, BeginOutcome::Travelling { .. }));
    assert!(body(&sim).leg.unwrap().points_mm.contains(&SHOP_DOOR));
    step_smoothly(&mut sim, |s| body(s).at_slot == Some(BED_SLOT));
    let stats = sim.nav_stats();
    assert_eq!((stats.fallbacks, stats.resyncs), (0, 0));
}

/// Bis der Körper auf der Straße ist, vor der Tür der Bäckerei. Liefert die
/// Ankunft dort laut Simulation.
fn approach_bakery(sim: &mut SimWorld, entity: Entity, p: &Places) -> SimTime {
    go_to_counter(sim, entity);
    step_smoothly(sim, |s| location(s, entity) == p.street);
    let task = sim.world().get::<CurrentTask>(entity).unwrap();
    match task.phase {
        TaskPhase::Travelling {
            next, leg_arrival, ..
        } if next == p.bakery => leg_arrival,
        _ => panic!("nicht auf dem Weg zur Bäckerei: {:?}", task.phase),
    }
}

/// Steht der Körper auf der Straße abgewiesen vor der Tür der Bäckerei, dicht
/// davor, aber ohne sie zu berühren?
fn waits_at_shop_door(sim: &SimWorld, p: &Places) -> bool {
    let at = body(sim);
    let gap = len_mm(at.pos_mm, SHOP_DOOR);
    let near = u64::from(DOOR_STOP_MM.unsigned_abs());
    at.leg.is_none()
        && at.tile == Some(tile(p.street))
        && (near - MAX_MM_PER_TICK..near).contains(&gap)
}

/// Issue #158: Die Bäckerei ist zu, bevor der Körper ihre Tür erreicht. Er
/// bleibt davor stehen, bis die Simulation ihn abweist, und geht von dort heim.
/// Der Ablauf ist der von LOD 2.
#[test]
fn abgewiesen_bleibt_vor_der_tuer() {
    let run = |full: bool| {
        let (mut sim, entity, p) = walker();
        if !full {
            (sim, _, _) = fixture(StraightBackend::default(), |_, _| ());
        }
        let arrival = approach_bakery_or_lod2(&mut sim, entity, &p, full);
        sim.set_place_locked(p.bakery, true);
        let aborted = |s: &SimWorld| s.world().get::<CurrentTask>(entity).is_none();
        if full {
            let edge = Some((p.street, p.bakery));
            assert_eq!(sim.refused_door(ID), edge);
            step_smoothly(&mut sim, |s| waits_at_shop_door(s, &p));
            let since = sim.now();
            let stands = body(&sim);
            assert!(since < arrival);
            step_smoothly(&mut sim, |s| {
                assert_eq!(body(s), stands);
                assert_eq!(s.refused_door(ID), edge.filter(|_| !aborted(s)));
                aborted(s)
            });
            assert_eq!(sim.now(), arrival + 1);
            quiet(&mut sim, ID, entity);
            assert!(!goes_home(&mut sim, p.street).contains(&SHOP_DOOR));
            assert_eq!(sim.nav_stats().turned_away, 1);
        } else {
            while !aborted(&sim) {
                sim.step();
            }
            quiet(&mut sim, ID, entity);
        }
        assert_eq!(location(&sim, entity), p.street);
        sim.run_until(SimTime::at(0, 12, 0), true);
        sim.state_hash_masked()
    };
    assert_eq!(run(true), run(false));
}

/// Wie [`approach_bakery`], auch ohne Körper.
fn approach_bakery_or_lod2(sim: &mut SimWorld, entity: Entity, p: &Places, full: bool) -> SimTime {
    if full {
        return approach_bakery(sim, entity, p);
    }
    go_to_counter(sim, entity);
    while location(sim, entity) != p.street {
        sim.step();
    }
    sim.now()
}

/// Die Tür geht auf, während der Körper davor wartet, oder erst im Tick der
/// Ankunft: Er geht hinein bis zur Theke, ohne Sprung.
#[test]
fn doch_noch_eingelassen() {
    for late in [false, true] {
        let (mut sim, entity, p) = walker();
        let arrival = approach_bakery(&mut sim, entity, &p);
        sim.set_place_locked(p.bakery, true);
        step_smoothly(&mut sim, |s| waits_at_shop_door(s, &p));
        if late {
            step_smoothly(&mut sim, |s| s.now() == arrival);
            assert!(waits_at_shop_door(&sim, &p));
        }
        sim.set_place_locked(p.bakery, false);
        assert_eq!(sim.refused_door(ID), None);
        sim.step();
        assert!(body(&sim).leg.unwrap().points_mm.contains(&SHOP_DOOR));
        step_smoothly(&mut sim, |s| body(s).at_slot == Some(COUNTER_SLOT));
        assert_eq!(location(&sim, entity), p.bakery);
        assert!(sim.world().get::<ActiveInteraction>(entity).is_some());
        let stats = sim.nav_stats();
        assert_eq!((stats.turned_away, stats.stuck()), (1, 0));
    }
}

/// Geht der Körper bei der Ankunft noch vor der offenen Tür, beginnt sein Weg
/// nicht neu.
#[test]
fn verspaetet_vor_offener_tuer() {
    let (mut sim, entity, p) = walker();
    let arrival = approach_bakery(&mut sim, entity, &p);
    let mut late = body(&sim);
    late.leg.as_mut().unwrap().arrive = arrival + 1_000;
    let (leg, edges) = (late.leg.clone(), sim.nav_stats().edges);
    sim.world_mut().entity_mut(entity).insert(late);
    while location(&sim, entity) != p.bakery {
        sim.step();
    }
    assert_eq!(body(&sim).tile, Some(tile(p.street)));
    assert_eq!((body(&sim).leg, sim.nav_stats().edges), (leg, edges));
}

/// Ein Durchgang ohne Türblatt hält genauso auf.
#[test]
fn abgewiesen_vor_dem_durchgang() {
    let (mut sim, entity, p) = fixture(StraightBackend::default(), |geo, _| {
        geo.portals[2].kind = EdgeKind::Passage;
    });
    sim.set_full_for_test(ID).unwrap();
    approach_bakery(&mut sim, entity, &p);
    sim.set_place_locked(p.bakery, true);
    step_smoothly(&mut sim, |s| waits_at_shop_door(s, &p));
}

/// Es zählt die Uhrzeit der Ankunft, nicht die an der Tür: So entscheidet der
/// Körper wie die Simulation, wenn der Laden (07:00 bis 18:00) dazwischen öffnet
/// oder schließt.
#[test]
fn abgewiesen_nach_der_uhr_der_ankunft() {
    let (mut sim, entity, p) = walker();
    let refused_at = |sim: &mut SimWorld, leg_arrival: SimTime| {
        let mut entity = sim.world_mut().entity_mut(entity);
        let mut task = entity.get_mut::<CurrentTask>().unwrap();
        let TaskPhase::Travelling {
            leg_arrival: at, ..
        } = &mut task.phase
        else {
            panic!("nicht unterwegs");
        };
        *at = leg_arrival;
        sim.refused_door(ID).is_some()
    };
    approach_bakery(&mut sim, entity, &p);
    for (hour, minute, refused) in [(6, 59, true), (7, 0, false), (17, 59, false), (18, 0, true)] {
        let at = SimTime::at(0, hour, minute);
        assert_eq!(refused_at(&mut sim, at), refused, "{hour}:{minute:02}");
    }
}

/// Auf einer Treppe über der Tür hält niemand an, und auf einer Treppe selbst
/// gibt es keine Tür.
#[test]
fn nur_vor_der_tuer_selbst() {
    let (mut sim, entity, p) = walker();
    approach_bakery(&mut sim, entity, &p);
    sim.set_place_locked(p.bakery, true);
    let [x, _, z] = SHOP_DOOR;
    for (y, waits) in [(1_500, false), (80, true)] {
        let from = [x, y, z + 500];
        let leg = LegPath::new(sim.now(), 50, vec![from, SHOP_DOOR], vec![None], None, None);
        let above = Body {
            leg: Some(leg),
            ..Body::standing(from, 0, Some(tile(p.street)))
        };
        sim.world_mut().entity_mut(entity).insert(above);
        wait_at_door(sim.world_mut(), ID, entity);
        assert_eq!(body(&sim).leg.is_none(), waits, "{y} mm");
    }

    let (mut sim, entity, p) = fixture(StraightBackend::default(), |geo, _| {
        geo.portals[2].kind = EdgeKind::Stairs;
    });
    sim.set_full_for_test(ID).unwrap();
    approach_bakery(&mut sim, entity, &p);
    sim.set_place_locked(p.bakery, true);
    assert_eq!(sim.refused_door(ID), None);
}

/// Gibt es zu Fuß keinen Weg vom Körper zum Ort der Simulation, wird er
/// gezählt umgesetzt.
#[test]
fn abgleich_zaehlt() {
    let (mut sim, entity, p) = fixture(StraightBackend::default(), |geo, p| {
        geo.pair_portal
            .retain(|&((a, b), _)| a != p.bath && b != p.bath);
    });
    sim.set_full_for_test(ID).unwrap();
    let bath = Body::standing([5_000, 0, 1_000], 0, Some(tile(p.bath)));
    sim.world_mut()
        .entity_mut(entity)
        .insert((Location { place: p.street }, bath));
    go_to_counter(&mut sim, entity);
    let stats = sim.nav_stats();
    assert_eq!((stats.resyncs, stats.stuck()), (1, 1));
    assert_eq!(
        stats.last_stuck,
        Some(Stuck {
            at: sim.now(),
            agent: ID,
            place: p.street,
            kind: StuckKind::Resync,
        })
    );
    let nav = sim.world().resource::<Nav>();
    let at = nav.standpoint(ID, nav.geometry.place(p.street).unwrap());
    let leg = body(&sim).leg.unwrap();
    assert_eq!(leg.points_mm[0], at);
    assert_eq!(leg.tiles[0], Some(tile(p.street)));
}

/// Backend, in dem die Fläche um den Zugangspunkt der Theke gesperrt ist, von
/// `z0` bis 1 800 mm.
fn verstellt(z0: i32) -> StraightBackend {
    StraightBackend {
        blocked: vec![BED],
        cut_off: vec![[6_500, z0, 7_500, 1_800]],
    }
}

/// Ist der Zugangspunkt verstellt, geht der Körper zu einem begehbaren Punkt
/// daneben und von dort zum Slot, ebenso auf dem Rückweg. Die Interaktion
/// läuft, nichts gilt als Festhänger, und die Simulation bleibt gleich.
#[test]
fn verstellter_slot_versetzt() {
    let run = |full: bool| {
        let (mut sim, entity, p) = fixture(verstellt(1_200), |_, _| ());
        if full {
            sim.set_full_for_test(ID).unwrap();
            go_to_counter(&mut sim, entity);
            step_smoothly(&mut sim, |s| location(s, entity) == p.street);
            let leg = body(&sim).leg.unwrap();
            on_mesh(&leg);
            step_smoothly(&mut sim, |s| body(s).at_slot == Some(COUNTER_SLOT));
            assert!(sim.world().get::<ActiveInteraction>(entity).is_some());
            assert_eq!(body(&sim).pos_mm, [7_000, 0, 1_000]);
            let stats = sim.nav_stats();
            assert_eq!((stats.displaced, stats.stuck()), (1, 0));

            finish(&mut sim, entity);
            sim.step();
            let leg = body(&sim).leg.unwrap();
            on_mesh(&leg);
            step_smoothly(&mut sim, |s| body(s).leg.is_none());
            assert_eq!(body(&sim).pos_mm, standpoint(&sim, p.bakery));
            let stats = sim.nav_stats();
            assert_eq!((stats.displaced, stats.stuck()), (2, 0));
            assert_eq!(stats.last_stuck, None);
        } else {
            go_to_counter(&mut sim, entity);
        }
        sim.run_until(SimTime::at(0, 9, 0), true);
        sim.state_hash_masked()
    };
    // Jeder Punkt auf dem Netz liegt außerhalb der abgeschnittenen Fläche.
    fn on_mesh(leg: &LegPath) {
        let on = leg.tiles.iter().zip(leg.points_mm.windows(2));
        for (_, ends) in on.filter(|(tile, _)| tile.is_some()) {
            for &[x, _, z] in ends {
                let inside = (6_501..7_500).contains(&x) && (1_201..1_800).contains(&z);
                assert!(!inside, "{ends:?} in {leg:?}");
            }
        }
    }
    assert_eq!(run(true), run(false));
}

/// Wohin der Körper versetzt wird, steht im Hash; die Zähler nicht.
#[test]
fn versetzt_im_hash() {
    let run = |z0| {
        let (mut sim, entity, p) = fixture(verstellt(z0), |_, _| ());
        sim.set_full_for_test(ID).unwrap();
        go_to_counter(&mut sim, entity);
        step_smoothly(&mut sim, |s| location(s, entity) == p.street);
        assert_eq!(sim.nav_stats().displaced, 1);
        sim
    };
    let (mut near, mut far) = (run(1_200), run(900));
    assert_eq!(near.state_hash_masked(), far.state_hash_masked());
    assert_ne!(near.state_hash(), far.state_hash());

    let mut counted = run(1_200);
    let mut stats = counted.world_mut().resource_mut::<NavStats>();
    stats.displaced += 1;
    stats.late += 1;
    stats.last_stuck = Some(Stuck {
        at: SimTime(0),
        agent: ID,
        place: PlaceId(1),
        kind: StuckKind::Late,
    });
    assert_eq!(counted.state_hash(), near.state_hash());
}

/// Ist auch der Umkreis des Zugangspunkts zu, geht der Körper gerade; das zählt
/// als Festhänger mit Ort, Agent und Zeit.
#[test]
fn unerreichbar_ersatz() {
    let backend = StraightBackend {
        cut_off: vec![[5_900, 400, 8_100, 2_600]],
        ..Default::default()
    };
    let (mut sim, entity, p) = fixture(backend, |_, _| ());
    sim.set_full_for_test(ID).unwrap();
    go_to_counter(&mut sim, entity);
    step_smoothly(&mut sim, |s| location(s, entity) == p.street);
    let depart = body(&sim).leg.unwrap().depart;
    step_smoothly(&mut sim, |s| body(s).at_slot == Some(COUNTER_SLOT));
    let stats = sim.nav_stats();
    assert_eq!((stats.fallbacks, stats.resyncs, stats.displaced), (1, 0, 0));
    assert_eq!(
        stats.last_stuck,
        Some(Stuck {
            at: depart,
            agent: ID,
            place: p.bakery,
            kind: StuckKind::Fallback,
        })
    );
}

/// Neben einer verstellten Tür geht der Körper bis zum nächsten begehbaren
/// Punkt, dann aber ohne Netz durch das Hindernis. Das ist eine Ersatzstrecke,
/// kein versetztes Ziel.
#[test]
fn verstellte_tuer_ist_ersatz() {
    let backend = StraightBackend {
        cut_off: vec![[1_500, 3_300, 2_500, 3_900]],
        ..Default::default()
    };
    let (mut sim, entity, p) = fixture(backend, |geo, p| {
        let ends = [
            (Some(p.living), [2_000, 0, 3_600]),
            (Some(p.street), [2_000, 0, 4_400]),
        ];
        geo.portals[1] = portal(1, EdgeKind::Door, (p.living, p.street), &ends);
    });
    sim.set_full_for_test(ID).unwrap();
    go_to_counter(&mut sim, entity);
    let leg = body(&sim).leg.unwrap();
    let through = [[2_000, 0, 3_100], [2_000, 0, 4_400]];
    let door = leg.points_mm.windows(2).position(|w| w == through);
    assert_eq!(leg.tiles[door.expect("neben der Tür")], None, "{leg:?}");
    let stats = sim.nav_stats();
    assert_eq!((stats.fallbacks, stats.displaced), (1, 0));
    let stuck = stats.last_stuck.map(|s| (s.place, s.kind));
    assert_eq!(stuck, Some((p.living, StuckKind::Fallback)));
}

/// Versetzt wird höchstens um 1 m: Liegt der nächste begehbare Punkt weiter
/// weg, ist es eine Ersatzstrecke.
#[test]
fn versetzt_nur_in_der_naehe() {
    let run = |half: i32| {
        let backend = StraightBackend {
            blocked: vec![[7_000 - half, 400, 7_000 + half, 1_500 + half]],
            ..Default::default()
        };
        let (mut sim, entity, p) = fixture(backend, |_, _| ());
        sim.set_full_for_test(ID).unwrap();
        go_to_counter(&mut sim, entity);
        step_smoothly(&mut sim, |s| location(s, entity) == p.street);
        let stats = sim.nav_stats();
        (stats.displaced, stats.fallbacks)
    };
    assert_eq!(run(900), (1, 0));
    assert_eq!(run(1_300), (0, 1));
}

/// Ein Umweg über eine ferne Tür: Kommt der Körper mehr als 360 Ticks nach der
/// Simulation an, zählt das als Festhänger, genau 360 noch nicht.
#[test]
fn spaeter_koerper_zaehlt() {
    let far_door = |geo: &mut NavGeometry, p: &Places, z: i32| {
        let far = [2_000, 0, z];
        let ends = [(Some(p.living), far), (Some(p.street), far)];
        geo.portals[1] = portal(1, EdgeKind::Door, (p.living, p.street), &ends);
    };
    let (sim, _, p) = fixture(StraightBackend::default(), |_, _| ());
    let ticks = {
        let places = sim.world().resource::<PlaceIndex>();
        places.edge_ticks(p.living, p.street).unwrap()
    };
    // Kleinste Entfernung der Tür, bei der der Weg `lag` Ticks zu lange dauert.
    let door_for = |lag: u64| {
        let body = Body::standing(standpoint(&sim, p.living), 0, Some(tile(p.living)));
        let (mut low, mut high) = (4_000, 100_000);
        while low < high {
            let z = i32::midpoint(low, high);
            let mut geo = geometry(&p);
            far_door(&mut geo, &p, z);
            let nav = Nav::new(Arc::new(StraightBackend::default()), geo).unwrap();
            let end = LegEnd::Standpoint;
            let built = nav.build_leg(ID, &body, (p.living, p.street), end, sim.now(), |_| 1);
            match built.unwrap().leg.total_mm().div_ceil(MAX_MM_PER_TICK) < ticks + lag {
                true => low = z + 1,
                false => high = z,
            }
        }
        low
    };
    for (lag, late) in [(LATE_TICKS, 0), (LATE_TICKS + 1, 1)] {
        let door = door_for(lag);
        let (mut sim, entity, _) = fixture(StraightBackend::default(), |geo, p| {
            far_door(geo, p, door);
        });
        sim.set_full_for_test(ID).unwrap();
        go_to_counter(&mut sim, entity);
        let stats = sim.nav_stats();
        assert_eq!((stats.max_lag_ticks, stats.late), (lag, late));
        let stuck = stats.last_stuck.map(|s| (s.place, s.kind));
        assert_eq!(stuck, (late > 0).then_some((p.street, StuckKind::Late)));
        assert_eq!(stats.stuck(), late);
    }
}

/// Ein Umweg, den die Kantenzeit nicht kennt. Der Körper hält das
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

/// Eine Kante ohne Übergabepunkte (Tram) hat keinen Körperweg. Der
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

/// Ein Ort ohne Kachel: Der Körper steht dort in keiner Kachel und an keinem
/// Slot; auf dem Rückweg ist er wieder am Standpunkt.
#[test]
fn ort_ohne_kachel() {
    let (mut sim, entity, p) = fixture(StraightBackend::default(), |geo, p| {
        geo.places.retain(|q| q.place != p.bakery);
        geo.tiles.retain(|t| t.place != p.bakery);
        // Die Theke steht hier an der Straße: Der Körper kommt von einem Slot.
        geo.slots[COUNTER_SLOT as usize].place = p.street;
    });
    sim.set_full_for_test(ID).unwrap();
    go_to_counter(&mut sim, entity);
    step_smoothly(&mut sim, |s| location(s, entity) == p.street);
    let at_slot = Body {
        at_slot: Some(COUNTER_SLOT),
        ..Body::standing([7_000, 0, 5_000], 0, Some(tile(p.street)))
    };
    sim.world_mut().entity_mut(entity).insert(at_slot);
    step_smoothly(&mut sim, |s| location(s, entity) == p.bakery);
    let gone = body(&sim);
    assert_eq!((gone.tile, gone.at_slot, gone.leg), (None, None, None));

    abort_for_test(sim.world_mut(), entity, AbortReason::Interrupted);
    set_needs(&mut sim, entity, &[("energy", 5.0)]);
    let _ = begin(&mut sim, entity, "bed.sleep", "bed");
    while location(&sim, entity) == p.bakery {
        assert_eq!(body(&sim).tile, None);
        sim.step();
    }
    assert_eq!(body(&sim).tile, Some(tile(p.street)));
    assert_eq!(sim.nav_stats().resyncs, 0);
}

/// Ein Slot zählt nur, wenn er im Ort des Agenten liegt.
#[test]
fn slot_nur_am_eigenen_ort() {
    let (sim, _, p) = walker();
    let nav = sim.world().resource::<Nav>();
    let bed = object_id("ai_test", "bed");
    assert_eq!(nav.slot_at(bed, "sleep", p.living), Some(BED_SLOT));
    assert_eq!(nav.slot_at(bed, "sleep", p.bath), None);
    assert_eq!(nav.slot_at(bed, "sit", p.living), None);
}

/// Parken setzt den Körper mit um.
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

/// Der Zähler steigt nur beim Wechsel und fällt mit dem Agenten. Solange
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

/// Mit Körper ist jeder Tick ein Ereignis, sonst der nächste Termin. Der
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

/// Ohne Navigation, ohne Kachel und unterwegs verweigert der Haken.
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

/// Außerhalb des verlustfreien Bereichs und mit Körpern in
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

/// Slot im selben Raum. Die Interaktion beginnt sofort, der Körper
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

/// Beim Warten auf den Mitakteur geht der Körper schon zum Slot. Kommt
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

/// Zwei stehen an, der Agent in LOD 0 kommt dazu. Seine letzte Kante
/// endet am dritten Warteplatz; er rückt mit der Schlange vor und geht
/// zuletzt an die Theke, ohne Sprung.
#[test]
fn schlange_rueckt_vor() {
    let (mut sim, entity, p) = fixture(StraightBackend::default(), |_, _| ());
    let baker = spawn_baker(&mut sim, p.bakery);
    sim.set_full_for_test(ID).unwrap();
    let shop = Binding::Place(p.bakery);
    for id in [2, 3] {
        queue_up(&mut sim, AgentId(id), p.bakery);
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

/// Läuft, bis der Agent keinen Task mehr hat.
fn finish(sim: &mut SimWorld, entity: Entity) {
    step_smoothly(sim, |s| s.world().get::<CurrentTask>(entity).is_none());
}

fn standpoint(sim: &SimWorld, place: PlaceId) -> [i32; 3] {
    let nav = sim.world().resource::<Nav>();
    nav.standpoint(ID, nav.geometry.place(place).unwrap())
}

/// Der Task endet am Slot, und die Aktionswahl im nächsten Tick findet nichts:
/// Der Körper geht mit Nenntempo zum Standpunkt und macht den Slot frei. Die
/// Simulation bleibt gleich.
#[test]
fn untaetig_zum_standpunkt() {
    let run = |full: bool| {
        let backend = StraightBackend {
            blocked: vec![BED],
            ..Default::default()
        };
        let (mut sim, entity, p) = fixture(backend, |_, _| ());
        if full {
            sim.set_full_for_test(ID).unwrap();
        }
        go_to_counter(&mut sim, entity);
        while sim.world().get::<CurrentTask>(entity).is_some() {
            sim.step();
        }
        // Bis zur Aktionswahl bleibt der Körper stehen.
        let ended = sim.now();
        let at = full.then(|| body(&sim));
        sim.step();
        // Eine ergebnislose Aktionswahl hält ihn später nicht auf.
        schedule_wake(sim.world_mut(), ID, entity, ended + 4);
        if let Some(at) = at {
            assert_eq!((at.at_slot, at.leg.as_ref()), (Some(COUNTER_SLOT), None));
            let leg = body(&sim).leg.unwrap();
            assert_eq!(leg.depart, ended);
            assert_eq!(leg.arrive - leg.depart, inner_ticks(leg.total_mm()));
            let goal = standpoint(&sim, p.bakery);
            assert_eq!(leg.points_mm, [at.pos_mm, [7_000, 0, 1_500], goal]);
            step_smoothly(&mut sim, |s| body(s).leg.is_none());
            assert_eq!(sim.now(), leg.arrive + 1);
            let there = body(&sim);
            assert_eq!((there.pos_mm, there.at_slot), (goal, None));
            for _ in 0..200 {
                sim.step();
            }
            assert_eq!(body(&sim), there);
            let stats = sim.nav_stats();
            assert_eq!((stats.idle, stats.inner, stats.cut_short), (1, 0, 0));
            assert_eq!((stats.fallbacks, stats.resyncs), (0, 0));
        }
        sim.run_until(SimTime::at(0, 9, 0), true);
        sim.state_hash_masked()
    };
    assert_eq!(run(true), run(false));
}

/// Auch eine Interaktion ohne Task beschäftigt den Agenten: Der Körper bleibt
/// am Slot, bis sie endet.
#[test]
fn interaktion_ohne_task_haelt_am_slot() {
    let (mut sim, entity, _) = walker();
    let bed = sim.world().resource::<ObjectIndex>().0[&object_id("ai_test", "bed")];
    let npc = InteractionContext::npc(true, false);
    let ends_at = sim
        .start_interaction_with_duration(entity, bed, "bed.sleep", npc, Some(100))
        .unwrap();
    let mut lying = Body::standing([600, 0, 1_000], 9_000, body(&sim).tile);
    lying.at_slot = Some(BED_SLOT);
    sim.world_mut().entity_mut(entity).insert(lying.clone());
    quiet(&mut sim, ID, entity);
    while sim.now() < ends_at {
        sim.step();
        assert_eq!(body(&sim), lying, "{:?}", sim.now());
    }
    for _ in 0..3 {
        sim.step();
    }
    assert_eq!((sim.nav_stats().idle, body(&sim).at_slot), (1, None));
}

/// Bekommt der Agent gleich eine neue Aufgabe, geht der Körper nicht erst los:
/// Der nächste Weg beginnt am Slot. Kommt sie unterwegs, beginnt er dort, wo
/// der Körper gerade ist.
#[test]
fn neue_aufgabe_statt_standpunkt() {
    let (mut sim, entity, _) = walker();
    go_to_counter(&mut sim, entity);
    finish(&mut sim, entity);
    set_needs(&mut sim, entity, &[("energy", 5.0)]);
    let _ = begin(&mut sim, entity, "bed.sleep", "bed");
    assert_eq!(body(&sim).leg.unwrap().points_mm[0], [7_000, 0, 1_000]);
    sim.step();
    assert_eq!(sim.nav_stats().idle, 0);
    step_smoothly(&mut sim, |s| body(s).at_slot == Some(BED_SLOT));

    abort_for_test(sim.world_mut(), entity, AbortReason::Interrupted);
    quiet(&mut sim, ID, entity);
    for _ in 0..10 {
        sim.step();
    }
    assert_eq!(sim.nav_stats().idle, 1);
    let on_the_way = body(&sim);
    assert!(on_the_way.leg.is_some());
    let _ = begin(&mut sim, entity, "bed.sleep", "bed");
    let back = body(&sim).leg.unwrap();
    assert_eq!(back.end_slot, Some(BED_SLOT));
    assert!(len_mm(back.points_mm[0], on_the_way.pos_mm) <= MAX_MM_PER_TICK);
    step_smoothly(&mut sim, |s| body(s).at_slot == Some(BED_SLOT));
    let stats = sim.nav_stats();
    assert_eq!((stats.fallbacks, stats.resyncs, stats.cut_short), (0, 0, 0));
}

/// Die Interaktion endet, bevor der Körper am Slot ist: Er kehrt um und geht
/// zum Standpunkt. Mit derselben Aufgabe geht er einfach weiter.
#[test]
fn innenweg_ueberlebt_den_task() {
    let (mut sim, entity, p) = walker();
    set_needs(&mut sim, entity, &[("energy", 5.0)]);
    let _ = begin(&mut sim, entity, "bed.sleep", "bed");
    let leg = body(&sim).leg;
    sim.step();
    sim.step();
    abort_for_test(sim.world_mut(), entity, AbortReason::Interrupted);
    assert_eq!(sim.nav_stats().cut_short, 1);
    let _ = begin(&mut sim, entity, "bed.sleep", "bed");
    assert_eq!(body(&sim).leg, leg);

    abort_for_test(sim.world_mut(), entity, AbortReason::Interrupted);
    quiet(&mut sim, ID, entity);
    sim.step();
    assert_eq!(body(&sim).leg.unwrap().end_slot, None);
    step_smoothly(&mut sim, |s| body(s).leg.is_none());
    assert_eq!(body(&sim).pos_mm, standpoint(&sim, p.living));
    let stats = sim.nav_stats();
    assert_eq!((stats.inner, stats.idle, stats.cut_short), (1, 1, 2));
}

/// Wer schon beim Wechsel in LOD 0 untätig ist, steht am Standpunkt und bleibt
/// dort.
#[test]
fn untaetig_beim_wechsel() {
    let (mut sim, _, p) = walker();
    let at = body(&sim);
    assert_eq!(at.pos_mm, standpoint(&sim, p.living));
    for _ in 0..50 {
        sim.step();
    }
    assert_eq!(body(&sim), at);
    assert_eq!(sim.nav_stats(), NavStats::default());
}

/// Stellt `id` in der Bäckerei an.
fn queue_up(sim: &mut SimWorld, id: AgentId, bakery: PlaceId) -> Entity {
    let other = sim.spawn_agent(id);
    let known = home_known(sim);
    sim.place_agent(other, bakery, known);
    set_needs(sim, other, &[]);
    quiet(sim, id, other);
    let shop = Binding::Place(bakery);
    let outcome = begin_task_as(sim, (id, other), STAND_IN_LINE, "shop", shop);
    assert!(matches!(outcome, BeginOutcome::Queued { .. }));
    other
}

/// Zwei kommen im selben Tick an die leere Schlange und haben denselben Platz
/// vor Augen. Wer hinten landet, geht noch im Tick der Ankunft an seinen
/// Platz. Gibt er auf, geht er zum Standpunkt.
#[test]
fn platz_steht_im_tick_der_ankunft_fest() {
    let (mut sim, entity, p) = fixture(StraightBackend::default(), |_, _| ());
    spawn_baker(&mut sim, p.bakery);
    let first = AgentId(0);
    let other = sim.spawn_agent(first);
    let known = home_known(&sim);
    sim.place_agent(other, p.living, known);
    set_needs(&mut sim, other, &[]);
    quiet(&mut sim, first, other);
    sim.set_full_for_test(ID).unwrap();
    let shop = Binding::Place(p.bakery);
    for who in [(first, other), (ID, entity)] {
        let outcome = begin_task_as(&mut sim, who, STAND_IN_LINE, "shop", shop);
        assert!(matches!(outcome, BeginOutcome::Travelling { .. }));
    }
    step_smoothly(&mut sim, |s| location(s, entity) == p.bakery);
    assert_eq!(sim.world().resource::<Queues>().position(ID), Some(1));
    let leg = body(&sim).leg.unwrap();
    assert_eq!(leg.end_slot, Some(W1 + 1));
    assert_eq!(leg.depart + 1, sim.now());
    step_smoothly(&mut sim, |s| body(s).at_slot == Some(W1 + 1));

    abort_for_test(sim.world_mut(), entity, AbortReason::Impatience);
    settle_queues(sim.world_mut());
    quiet(&mut sim, ID, entity);
    sim.step();
    step_smoothly(&mut sim, |s| body(s).leg.is_none());
    assert_eq!(body(&sim).pos_mm, standpoint(&sim, p.bakery));
}

/// Füllt sich die Schlange, während der Agent unterwegs ist, endet seine
/// letzte Kante am letzten Warteplatz. Angekommen findet er keinen Platz und
/// geht zum Standpunkt.
#[test]
fn volle_schlange() {
    let (mut sim, entity, p) = fixture(StraightBackend::default(), |_, _| ());
    spawn_baker(&mut sim, p.bakery);
    sim.set_full_for_test(ID).unwrap();
    let shop = Binding::Place(p.bakery);
    let outcome = begin_task_as(&mut sim, (ID, entity), STAND_IN_LINE, "shop", shop);
    assert!(matches!(outcome, BeginOutcome::Travelling { .. }));
    for id in 2..=7 {
        queue_up(&mut sim, AgentId(id), p.bakery);
    }
    step_smoothly(&mut sim, |s| location(s, entity) == p.street);
    assert_eq!(body(&sim).leg.unwrap().end_slot, Some(W1 + 5));
    finish(&mut sim, entity);
    assert_eq!(location(&sim, entity), p.bakery);
    quiet(&mut sim, ID, entity);
    sim.step();
    step_smoothly(&mut sim, |s| body(s).leg.is_none());
    assert_eq!(body(&sim).pos_mm, standpoint(&sim, p.bakery));
}

/// Die Bäckerei wird abgeschlossen, während der Agent auf dem Weg zu ihr ist,
/// und einen anderen Weg gibt es nicht: Der Task bricht mit `Unreachable` ab,
/// seine Kompensation läuft genau einmal. Der Körper steht dann am Standpunkt
/// auf der Straße und bleibt dort, und die Simulation bleibt gleich.
#[test]
fn verschlossen_ohne_umweg() {
    let run = |full: bool| {
        let (mut sim, entity, p) = fixture(StraightBackend::default(), |_, _| ());
        let tap = object_id("ai_test", "tap");
        sim.spawn_object(tap, "faucet", p.living).unwrap();
        if full {
            sim.set_full_for_test(ID).unwrap();
        }
        let choice = TaskChoice {
            task_id: LOCKED_OUT.into(),
            bindings: BTreeMap::from([
                ("tap".to_owned(), Binding::Object(tap)),
                ("shop".to_owned(), Binding::Place(p.bakery)),
            ]),
            first_target: None,
        };
        let access = agent_access(sim.world(), entity);
        let outcome = begin_task(sim.world_mut(), ID, entity, choice, &access);
        assert!(matches!(outcome, BeginOutcome::Interacting { .. }));
        while !travels_to(&sim, entity, p.street) {
            sim.step();
        }
        step_all(&mut sim, 40);
        sim.set_place_locked(p.bakery, true);
        let before = full.then(|| body(&sim));
        while sim.world().get::<CurrentTask>(entity).is_some() {
            sim.step();
        }
        quiet(&mut sim, ID, entity);
        let events = sim.drain_task_events();
        let count = |f: fn(&TaskEventKind) -> bool| events.iter().filter(|e| f(&e.kind)).count();
        let aborted = |k: &_| matches!(k, TaskEventKind::Aborted(AbortReason::Unreachable));
        let compensated = |k: &_| matches!(k, TaskEventKind::CompensationRan { .. });
        assert_eq!((count(aborted), count(compensated)), (1, 1), "{events:?}");

        let stopped = full.then(|| body(&sim));
        step_all(&mut sim, 5 * REST_CHECK_TICKS);
        if let Some(stopped) = stopped {
            assert!(before.unwrap().leg.is_some());
            assert_eq!(stopped.leg, None);
            assert_eq!(stopped.pos_mm, standpoint(&sim, p.street));
            assert_eq!(body(&sim), stopped);
            let stats = sim.nav_stats();
            assert_eq!((stats.idle, stats.sidesteps, stats.stuck()), (0, 0, 0));
            assert_eq!(stats.sent_home, 0);
        }
        sim.run_until(SimTime::at(0, 9, 0), true);
        sim.state_hash_masked()
    };
    assert_eq!(run(true), run(false));
}

/// Geht der Agent gerade nach `place`?
fn travels_to(sim: &SimWorld, entity: Entity, place: PlaceId) -> bool {
    let task = sim.world().get::<CurrentTask>(entity);
    task.is_some_and(|t| matches!(t.phase, TaskPhase::Travelling { next, .. } if next == place))
}

/// Die ersten `n` Agenten ab `from` mit dem Standpunkt `home` in der Bäckerei.
fn standing_at(p: &Places, home: [i32; 3], from: u32, n: usize) -> Vec<AgentId> {
    let geo = geometry(p);
    let bakery = geo.place(p.bakery).unwrap();
    let ids = (from..).map(AgentId);
    ids.filter(|&id| standpoint_mm(id, bakery) == home)
        .take(n)
        .collect()
}

/// `n` Agenten mit demselben Standpunkt, und dieser. Mitten im Raum, damit
/// rundum Platz ist.
fn same_standpoint(p: &Places, n: usize) -> ([i32; 3], Vec<AgentId>) {
    let home = [8_000, 0, 2_000];
    (home, standing_at(p, home, 1_000, n))
}

/// Backend, in dem rund um `[8000, 0, 2000]` nur der Punkt selbst begehbar ist.
fn no_room() -> StraightBackend {
    StraightBackend {
        cut_off: vec![
            [6_900, 900, 9_100, 1_900],
            [6_900, 2_100, 9_100, 3_100],
            [6_900, 1_800, 7_900, 2_200],
            [8_100, 1_800, 9_100, 2_200],
        ],
        ..Default::default()
    }
}

/// Lässt `id` ohne Slot in der Bäckerei warten: Er steht, ist aber beschäftigt.
fn wait_in_shop(sim: &mut SimWorld, id: AgentId, entity: Entity) {
    let counter = Binding::Object(object_id("ai_test", "counter"));
    let _ = begin_task_as(sim, (id, entity), WAIT, "counter", counter);
    assert!(sim.world().get::<CurrentTask>(entity).is_some());
}

/// Setzt den Körper ohne Weg nach `pos`.
fn stand(sim: &mut SimWorld, entity: Entity, pos: [i32; 3], tile: TileId) {
    let body = Body::standing(pos, 0, Some(tile));
    sim.world_mut().entity_mut(entity).insert(body);
}

/// Stellt untätige Agenten mit Körper in die Bäckerei, in dieser Reihenfolge.
fn idlers(sim: &mut SimWorld, p: &Places, ids: &[AgentId]) -> Vec<Entity> {
    let known = home_known(sim);
    let spawn = |&id: &AgentId| {
        let entity = sim.spawn_agent(id);
        sim.place_agent(entity, p.bakery, known.clone());
        set_needs(sim, entity, &[]);
        quiet(sim, id, entity);
        sim.set_full_for_test(id).unwrap();
        entity
    };
    ids.iter().map(spawn).collect()
}

fn points(sim: &SimWorld, ids: &[AgentId]) -> Vec<[i32; 3]> {
    ids.iter().map(|&id| sim.body(id).unwrap().pos_mm).collect()
}

/// Mehrere Untätige mit demselben Standpunkt: Der mit der kleinsten `AgentId`
/// bleibt, die übrigen weichen je einmal aus. Danach halten alle Abstand, und
/// eine Stunde lang rührt sich keiner mehr.
#[test]
fn gleicher_standpunkt_weicht_aus() {
    for n in [2, 5] {
        let (mut sim, _, p) = fixture(StraightBackend::default(), |_, _| ());
        let (home, ids) = same_standpoint(&p, n);
        // Wer zuerst da ist, zählt nicht.
        let arrived: Vec<AgentId> = ids.iter().rev().copied().collect();
        idlers(&mut sim, &p, &arrived);
        assert_eq!(points(&sim, &ids), vec![home; n]);
        step_all(&mut sim, 3 * REST_CHECK_TICKS);
        let at = points(&sim, &ids);
        assert_eq!(at[0], home);
        for (i, a) in at.iter().enumerate() {
            assert!(len_mm(*a, home) <= SIDE_RADIUS_MM as u64, "{at:?}");
            for b in &at[..i] {
                assert!(len_mm(*a, *b) >= REST_GAP_MM as u64, "{at:?}");
            }
        }
        step_all(&mut sim, SimTime::TICKS_PER_HOUR);
        assert_eq!(points(&sim, &ids), at);
        let stats = sim.nav_stats();
        assert_eq!(stats.sidesteps, n as u64 - 1);
        assert_eq!((stats.crowded, stats.idle, stats.stuck()), (0, 0, 0));
    }
}

/// Wer etwas tut, rührt sich nicht. Ihm weicht ein Untätiger auch mit kleinerer
/// `AgentId` aus.
#[test]
fn untaetiger_weicht_stehenden_aus() {
    fn run(change: impl Fn(&mut SimWorld, AgentId, Entity, [i32; 3])) -> (bool, bool) {
        let (mut sim, _, p) = fixture(StraightBackend::default(), |_, _| ());
        let (home, ids) = same_standpoint(&p, 2);
        let entities = idlers(&mut sim, &p, &ids);
        change(&mut sim, ids[1], entities[1], home);
        let before = points(&sim, &ids)[1];
        step_all(&mut sim, 3 * REST_CHECK_TICKS);
        let at = points(&sim, &ids);
        assert!(len_mm(at[0], at[1]) >= REST_GAP_MM as u64, "{at:?}");
        assert_eq!(sim.nav_stats().sidesteps, 1);
        (at[0] == home, at[1] == before)
    }
    let waits = |sim: &mut SimWorld, id, entity, _| wait_in_shop(sim, id, entity);
    // Gegenprobe: An einem Ruhepunkt weicht der mit der größeren `AgentId`.
    let rests = |sim: &mut SimWorld, _, entity, [x, y, z]: [i32; 3]| {
        let tile = sim.world().get::<Body>(entity).unwrap().tile.unwrap();
        stand(sim, entity, [x + 250, y, z - 250], tile);
    };
    assert_eq!(run(waits), (false, true));
    assert_eq!(run(rests), (true, false));
}

/// Bricht die Aufgabe ab; bis zum Abend kommt keine neue.
fn strand(sim: &mut SimWorld, entity: Entity) {
    abort_for_test(sim.world_mut(), entity, AbortReason::Interrupted);
    quiet(sim, ID, entity);
}

/// Der gestrandete Körper bricht nach spätestens [`REST_CHECK_TICKS`] auf und
/// geht ohne Sprung zu seinem Standpunkt in `place`. Dort rührt er sich eine
/// Stunde lang nicht mehr. Liefert die Punkte seines Wegs.
fn goes_home(sim: &mut SimWorld, place: PlaceId) -> Vec<[i32; 3]> {
    let (stopped, since) = (body(sim), sim.now());
    assert_eq!((stopped.leg.as_ref(), stopped.at_slot), (None, None));
    step_smoothly(sim, |s| body(s).leg.is_some());
    assert!(sim.now() - since <= REST_CHECK_TICKS);
    let leg = body(sim).leg.unwrap();
    assert_eq!(leg.points_mm[0], stopped.pos_mm);
    assert_eq!(leg.arrive - leg.depart, inner_ticks(leg.total_mm()));
    step_smoothly(sim, |s| body(s).leg.is_none());
    let at = body(sim);
    assert_eq!(at.pos_mm, standpoint(sim, place));
    assert_eq!((at.tile, at.at_slot), (Some(tile(place)), None));
    step_all(sim, SimTime::TICKS_PER_HOUR);
    assert_eq!(body(sim), at);
    let stats = sim.nav_stats();
    assert_eq!((stats.sent_home, stats.idle, stats.sidesteps), (1, 0, 0));
    let wrong = (stats.stuck(), stats.displaced, stats.crowded);
    assert_eq!(wrong, (0, 0, 0));
    leg.points_mm
}

/// Wen ein Abbruch auf der Kante stehen lässt und wer nichts zu tun hat, der
/// geht heim (Notiz 0042): durch die Tür zurück, egal auf welcher Seite er
/// steht, ob sein Ziel ihn abwies oder sein Ort inzwischen verschlossen ist.
#[test]
fn gestrandet_geht_heim() {
    // Hinter der Haustür, der Agent ist noch im Wohnraum.
    let (mut sim, entity, p) = walker();
    go_to_counter(&mut sim, entity);
    let street = Some(tile(p.street));
    step_smoothly(&mut sim, |s| body(s).tile == street);
    strand(&mut sim, entity);
    assert!(goes_home(&mut sim, p.living).contains(&HOME_DOOR));

    // Genau in der Tür, vor und hinter der Schwelle.
    for side in [|p: &Places| p.living, |p: &Places| p.street] {
        let (mut sim, entity, p) = walker();
        stand(&mut sim, entity, HOME_DOOR, tile(side(&p)));
        goes_home(&mut sim, p.living);
    }

    // Die Bäckerei weist ihn ab, als der Körper schon drin ist.
    let refused = |known_slot: bool| {
        let (mut sim, entity, p) = fixture(StraightBackend::default(), |geo, _| {
            if !known_slot {
                geo.slots.clear();
            }
        });
        sim.set_full_for_test(ID).unwrap();
        go_to_counter(&mut sim, entity);
        let bakery = Some(tile(p.bakery));
        step_smoothly(&mut sim, |s| body(s).tile == bakery);
        sim.set_place_locked(p.bakery, true);
        finish(&mut sim, entity);
        quiet(&mut sim, ID, entity);
        assert_eq!(
            (location(&sim, entity), body(&sim).tile),
            (p.street, bakery)
        );
        (sim, p)
    };
    let (mut sim, p) = refused(false);
    assert!(goes_home(&mut sim, p.street).contains(&SHOP_DOOR));
    // Steht er dort schon am Slot, macht er ihn wie jeder Untätige sofort frei.
    let (mut sim, p) = refused(true);
    assert_eq!(body(&sim).at_slot, Some(COUNTER_SLOT));
    sim.step();
    assert!(body(&sim).leg.unwrap().points_mm.contains(&SHOP_DOOR));
    step_smoothly(&mut sim, |s| body(s).leg.is_none());
    assert_eq!(body(&sim).pos_mm, standpoint(&sim, p.street));
    let stats = sim.nav_stats();
    assert_eq!((stats.idle, stats.sent_home, stats.stuck()), (1, 0, 0));

    // Er verlässt die Bäckerei, und sie schließt hinter dem Körper: Laut
    // Simulation ist er noch drin, also geht der Körper wieder hinein.
    let (mut sim, entity, p) = fixture(StraightBackend::default(), |_, _| ());
    settle_in(&mut sim, entity, p.bakery);
    sim.set_full_for_test(ID).unwrap();
    set_needs(&mut sim, entity, &[("energy", 5.0)]);
    let outcome = begin(&mut sim, entity, "bed.sleep", "bed");
    assert!(matches!(outcome, BeginOutcome::Travelling { .. }));
    step_smoothly(&mut sim, |s| body(s).tile == street);
    assert_eq!(location(&sim, entity), p.bakery);
    set_needs(&mut sim, entity, &[]);
    strand(&mut sim, entity);
    sim.set_place_locked(p.bakery, true);
    assert!(goes_home(&mut sim, p.bakery).contains(&SHOP_DOOR));
}

/// Setzt den Agenten untätig nach `place`.
fn settle_in(sim: &mut SimWorld, entity: Entity, place: PlaceId) {
    let known = home_known(sim);
    sim.place_agent(entity, place, known);
    quiet(sim, ID, entity);
}

/// Abbruch auf der Treppe: Auf dem Lauf und auf dem festen Stück darüber geht
/// der Körper zu dem Ort, in dem der Agent noch ist, hinunter wie hinauf.
#[test]
fn gestrandet_auf_der_treppe() {
    let [foot, top, edge, exit] = STAIRS;
    let on_flight = [2_900, 2_400, 1_000];
    let on_edge = [3_300, 2_800, 1_000];
    type Pick = fn(&Places) -> PlaceId;
    let (low, up): (Pick, Pick) = (|p| p.living, |p| p.bath);
    let run = |at, on: Pick, agent: Pick| {
        // Die Lochkante gehört in keiner Kachel zum Netz.
        let backend = StraightBackend {
            blocked: vec![[3_000, 500, 4_000, 1_500]],
            ..Default::default()
        };
        let (mut sim, entity, p) = fixture(backend, with_stairs);
        settle_in(&mut sim, entity, agent(&p));
        sim.set_full_for_test(ID).unwrap();
        stand(&mut sim, entity, at, tile(on(&p)));
        goes_home(&mut sim, agent(&p))
    };
    // Aufwärts abgebrochen: hinunter.
    let down = run(on_flight, low, low);
    assert_eq!(down.len(), 2);
    let down = run(on_edge, low, low);
    assert!(!down.contains(&edge) && !down.contains(&foot));
    // Abwärts abgebrochen: hinauf, nicht erst zum Antritt.
    assert_eq!(run(on_flight, low, up)[1..4], [top, edge, exit]);
    assert!(!run(on_edge, low, up).contains(&foot));
    assert!(!run(on_edge, up, up).contains(&top));

    // Ein Stockwerk höher genau über seinem Standpunkt ist nicht zu Hause.
    let (mut sim, entity, p) = fixture(StraightBackend::default(), with_stairs);
    settle_in(&mut sim, entity, p.living);
    sim.set_full_for_test(ID).unwrap();
    let [x, _, z] = standpoint(&sim, p.living);
    stand(&mut sim, entity, [x, 3_000, z], tile(p.bath));
    assert!(goes_home(&mut sim, p.living).contains(&top));
}

/// Kommt vor dem Aufbruch eine Aufgabe, geht der Körper von dort los, wo er
/// steht, kommt sie auf dem Heimweg, von dort, wo er gerade ist.
#[test]
fn aufgabe_statt_heimweg() {
    for walks_home in [false, true] {
        let (mut sim, entity, p) = walker();
        go_to_counter(&mut sim, entity);
        step_smoothly(&mut sim, |s| body(s).tile == Some(tile(p.street)));
        strand(&mut sim, entity);
        if walks_home {
            step_smoothly(&mut sim, |s| body(s).leg.is_some());
            step_all(&mut sim, 5);
        }
        let at = body(&sim);
        go_to_counter(&mut sim, entity);
        let leg = body(&sim).leg.unwrap();
        assert!(len_mm(leg.points_mm[0], at.pos_mm) <= MAX_MM_PER_TICK);
        assert_eq!(walks_home, leg.points_mm[0] != at.pos_mm);
        step_smoothly(&mut sim, |s| body(s).at_slot == Some(COUNTER_SLOT));
        let stats = sim.nav_stats();
        assert_eq!((stats.sent_home, stats.stuck()), (walks_home.into(), 0));
    }
}

/// Ein Abbruch genau im Tick einer Prüfung: Die Aktionswahl folgt erst im
/// nächsten Tick, bis dahin bleibt der Körper stehen. Findet sie eine Aufgabe,
/// geht er von dort los, sonst nach der nächsten Prüfung heim.
#[test]
fn abbruch_im_tick_der_pruefung() {
    let aborted = || {
        let (mut sim, entity, p) = walker();
        go_to_counter(&mut sim, entity);
        sim.step();
        step_smoothly(&mut sim, |s| s.now().is_aligned(REST_CHECK_TICKS));
        assert!(travels_to(&sim, entity, p.street) && body(&sim).leg.is_some());
        abort_for_test(sim.world_mut(), entity, AbortReason::Interrupted);
        let stopped = body(&sim);
        (sim, entity, stopped)
    };
    // Gegenprobe: Kommt keine Aufgabe mehr, geht er in diesem Tick heim.
    let (mut sim, entity, _) = aborted();
    quiet(&mut sim, ID, entity);
    sim.step();
    assert!(body(&sim).leg.is_some());
    assert_eq!(sim.nav_stats().sent_home, 1);

    for finds_task in [true, false] {
        let (mut sim, entity, stopped) = aborted();
        sim.step();
        assert_eq!(body(&sim), stopped);
        if finds_task {
            go_to_counter(&mut sim, entity);
            assert_eq!(body(&sim).leg.unwrap().points_mm[0], stopped.pos_mm);
        } else {
            step_all(&mut sim, REST_CHECK_TICKS - 1);
            assert_eq!(body(&sim), stopped);
        }
        assert_eq!(sim.nav_stats().sent_home, 0);
        sim.step();
        assert_eq!(sim.nav_stats().sent_home, u64::from(!finds_task));
    }
}

/// Wer nach dem Abbruch etwas tut, geht nicht heim: Wer sich schlafen legt, geht
/// ins Bett, und wer ohne Slot wartet, bleibt stehen.
#[test]
fn beschaeftigt_geht_nicht_heim() {
    let (mut sim, entity, p) = walker();
    stand(&mut sim, entity, HOME_DOOR, tile(p.street));
    set_needs(&mut sim, entity, &[("energy", 5.0)]);
    let outcome = begin(&mut sim, entity, "bed.sleep", "bed");
    assert!(matches!(outcome, BeginOutcome::Interacting { .. }));
    step_smoothly(&mut sim, |s| body(s).at_slot == Some(BED_SLOT));
    step_all(&mut sim, 3 * REST_CHECK_TICKS);
    assert_eq!(body(&sim).at_slot, Some(BED_SLOT));
    assert_eq!(sim.nav_stats().sent_home, 0);

    let (mut sim, entity, p) = fixture(StraightBackend::default(), |_, _| ());
    settle_in(&mut sim, entity, p.bakery);
    sim.set_full_for_test(ID).unwrap();
    wait_in_shop(&mut sim, ID, entity);
    stand(&mut sim, entity, SHOP_DOOR, tile(p.street));
    step_all(&mut sim, 3 * REST_CHECK_TICKS);
    assert_eq!(body(&sim).pos_mm, SHOP_DOOR);
    assert_eq!(sim.nav_stats(), NavStats::default());
}

/// Mehrere stranden am selben Punkt, im Raum oder vor der Tür: Jeder geht gleich
/// an einen eigenen Ruhepunkt, der mit der größten `AgentId` an den nächsten
/// freien. Wer schon ruht, weicht ihnen nicht aus, auch nicht mit einer
/// größeren.
#[test]
fn mehrere_gestrandete() {
    for outside in [false, true] {
        let (mut sim, _, p) = fixture(StraightBackend::default(), |_, _| ());
        let (home, ids) = same_standpoint(&p, 4);
        let entities = idlers(&mut sim, &p, &ids);
        let (from, on) = match outside {
            true => (SHOP_DOOR, p.street),
            false => ([home[0] + 130, 0, home[2] - 70], p.bakery),
        };
        for &entity in &entities[..3] {
            stand(&mut sim, entity, from, tile(on));
        }
        let nav = sim.world().resource::<Nav>();
        let bakery = nav.geometry.place(p.bakery).unwrap();
        let free = |q| has_gap(&[home], q);
        let nearest = nav.rest_points(bakery, home, free).next().unwrap();
        step_all(&mut sim, 5 * REST_CHECK_TICKS);
        let at = points(&sim, &ids);
        assert_eq!((at[3], at[2]), (home, nearest));
        for (i, a) in at.iter().enumerate() {
            for b in &at[..i] {
                assert!(len_mm(*a, *b) >= REST_GAP_MM as u64, "{at:?}");
            }
        }
        step_all(&mut sim, SimTime::TICKS_PER_HOUR);
        assert_eq!(points(&sim, &ids), at);
        let stats = sim.nav_stats();
        assert_eq!((stats.sent_home, stats.sidesteps), (3, 0));
        assert_eq!((stats.crowded, stats.stuck()), (0, 0));
    }
}

/// Am Rand des Raums ist kein Ruhepunkt, auch nicht auf dem Raster neben dem
/// Standpunkt: Wer dort strandet, geht heim.
#[test]
fn gestrandet_am_rand() {
    let (mut sim, _, p) = fixture(StraightBackend::default(), |_, _| ());
    let home = [9_500, 0, 2_000];
    let ids = standing_at(&p, home, 1_000, 1);
    let entities = idlers(&mut sim, &p, &ids);
    let edge = [home[0] + STANDPOINT_STEP_MM, 0, home[2]];
    assert!(side_points(home).any(|q| q == edge));
    stand(&mut sim, entities[0], edge, tile(p.bakery));
    step_all(&mut sim, 2 * REST_CHECK_TICKS);
    assert_eq!(points(&sim, &ids), [home]);
    assert_eq!(sim.nav_stats().sent_home, 1);
}

/// Ist zu Hause nirgends Platz, geht ein Gestrandeter trotzdem heim, zu seinem
/// Standpunkt, und bleibt dort.
#[test]
fn gestrandet_im_vollen_raum() {
    let (mut sim, _, p) = fixture(no_room(), |_, _| ());
    let (home, ids) = same_standpoint(&p, 2);
    let entities = idlers(&mut sim, &p, &ids);
    stand(&mut sim, entities[1], SHOP_DOOR, tile(p.street));
    step_all(&mut sim, 5 * REST_CHECK_TICKS);
    assert_eq!(points(&sim, &ids), [home; 2]);
    let stats = sim.nav_stats();
    assert_eq!((stats.sent_home, stats.sidesteps, stats.idle), (1, 0, 0));
    assert!(stats.crowded > 0);
}

/// Ist der Standpunkt unerreichbar, geht ein Gestrandeter so nah wie möglich
/// heran. Von da an geht er nicht bei jeder Prüfung wieder los.
#[test]
fn heimweg_neben_den_standpunkt() {
    let backend = StraightBackend {
        cut_off: vec![[7_900, 1_900, 8_100, 2_100]],
        ..Default::default()
    };
    let (mut sim, _, p) = fixture(backend, |_, _| ());
    let (home, ids) = same_standpoint(&p, 1);
    let entities = idlers(&mut sim, &p, &ids);
    stand(&mut sim, entities[0], SHOP_DOOR, tile(p.street));
    step_all(&mut sim, SimTime::TICKS_PER_HOUR);
    let at = points(&sim, &ids)[0];
    assert_eq!(len_mm(at, home), STANDPOINT_STEP_MM as u64);
    let stats = sim.nav_stats();
    assert_eq!((stats.sent_home, stats.displaced), (1, 1));

    // Erreichbar ist nur der Rand des Raums. Dort liegt kein Ruhepunkt, der
    // Körper gilt also weiter als gestrandet, geht aber nicht auf der Stelle.
    let backend = StraightBackend {
        cut_off: vec![[6_400, 400, 9_600, 3_600]],
        ..Default::default()
    };
    let (mut sim, _, p) = fixture(backend, |_, _| ());
    let ids = standing_at(&p, [9_500, 0, 2_000], 1_000, 1);
    let entities = idlers(&mut sim, &p, &ids);
    stand(&mut sim, entities[0], SHOP_DOOR, tile(p.street));
    step_all(&mut sim, SimTime::TICKS_PER_HOUR);
    assert_eq!(points(&sim, &ids), [[9_750, 0, 2_000]]);
    let stats = sim.nav_stats();
    assert_eq!((stats.sent_home, stats.displaced), (1, 1));
}

/// Findet der mit der größeren `AgentId` keinen Platz, weicht der andere.
#[test]
fn wer_platz_hat_weicht() {
    let backend = StraightBackend {
        // Alle Punkte des Rechten, die weit genug vom Linken liegen.
        cut_off: vec![
            [7_400, 900, 9_600, 1_800],
            [7_400, 2_200, 9_600, 3_100],
            [8_600, 1_700, 9_600, 2_300],
        ],
        ..Default::default()
    };
    let (mut sim, _, p) = fixture(backend, |_, _| ());
    let (home, mut ids) = same_standpoint(&p, 1);
    ids.extend(standing_at(&p, [8_500, 0, 2_000], ids[0].raw(), 1));
    idlers(&mut sim, &p, &ids);
    assert_eq!(points(&sim, &ids), [home, [8_500, 0, 2_000]]);
    step_all(&mut sim, SimTime::TICKS_PER_HOUR);
    assert_eq!(points(&sim, &ids), [[7_750, 0, 2_000], [8_500, 0, 2_000]]);
    // Nur die erste Suche des Rechten blieb ohne Ergebnis.
    let stats = sim.nav_stats();
    assert_eq!((stats.sidesteps, stats.crowded), (1, 1));
}

/// Geprüft wird alle 48 Ticks, und zwar erst, wenn alle Körper vorgerückt sind.
/// Wer noch zu einer Aufgabe unterwegs ist, zählt nicht.
#[test]
fn ausweichen_im_prueftick() {
    // Ticks bis zur Ankunft des anderen; ausgewichen wird immer nach 96.
    for walk in [50, 2 * REST_CHECK_TICKS] {
        let (mut sim, _, p) = fixture(StraightBackend::default(), |_, _| ());
        let (home, ids) = same_standpoint(&p, 2);
        let entities = idlers(&mut sim, &p, &ids);
        wait_in_shop(&mut sim, ids[0], entities[0]);
        let start = sim.now();
        assert!(start.is_aligned(REST_CHECK_TICKS));
        let path = vec![[9_000, 0, 3_500], home];
        let here = Some(tile(p.bakery));
        let leg = LegPath::new(start, walk, path, vec![here], here, None);
        let mut comes = Body::standing([9_000, 0, 3_500], 0, here);
        comes.start_leg(leg);
        sim.world_mut().entity_mut(entities[0]).insert(comes);
        while sim.body(ids[1]).unwrap().leg.is_none() {
            assert_eq!(sim.nav_stats().sidesteps, 0);
            sim.step();
        }
        let leg = sim.body(ids[1]).unwrap().leg.clone().unwrap();
        assert_eq!(leg.depart, start + 2 * REST_CHECK_TICKS, "Ankunft {walk}");
    }
}

/// Genau 600 mm sind genug, und durch eine Wand zählt niemand.
#[test]
fn abstand_genau_und_wand() {
    let run = |home: [i32; 3], at: [i32; 3], place: fn(&Places) -> PlaceId| {
        let (mut sim, _, p) = fixture(StraightBackend::default(), |_, _| ());
        let ids = [AgentId(500), standing_at(&p, home, 1_000, 1)[0]];
        let entities = idlers(&mut sim, &p, &ids);
        wait_in_shop(&mut sim, ids[0], entities[0]);
        stand(&mut sim, entities[0], at, tile(place(&p)));
        step_all(&mut sim, 3 * REST_CHECK_TICKS);
        sim.nav_stats().sidesteps
    };
    let home = [8_000, 0, 2_000];
    assert_eq!(run(home, [8_600, 0, 2_000], |p| p.bakery), 0);
    assert_eq!(run(home, [8_599, 0, 2_000], |p| p.bakery), 1);
    let wall = [6_500, 0, 2_000];
    assert_eq!(run(wall, [5_950, 0, 2_000], |p| p.bath), 0);
    assert_eq!(run(wall, [6_050, 0, 2_000], |p| p.bakery), 1);
}

/// Ist nirgends Platz, räumt ein Untätiger seinen Slot trotzdem: Er geht zu
/// seinem Standpunkt, auch wenn dort schon jemand steht. Beide bleiben dann.
#[test]
fn voller_raum_raeumt_den_slot() {
    let (mut sim, _, p) = fixture(no_room(), |_, _| ());
    let (home, ids) = same_standpoint(&p, 2);
    let entities = idlers(&mut sim, &p, &ids);
    let mut at_counter = Body::standing([7_000, 0, 1_000], 18_000, Some(tile(p.bakery)));
    at_counter.at_slot = Some(COUNTER_SLOT);
    sim.world_mut().entity_mut(entities[1]).insert(at_counter);
    sim.step();
    let leg = sim.body(ids[1]).unwrap().leg.clone().unwrap();
    assert_eq!((leg.end_slot, leg.points_mm.last()), (None, Some(&home)));
    // Beide suchen vergeblich, der andere sieht schon das Ziel des ersten.
    let stats = sim.nav_stats();
    assert_eq!((stats.idle, stats.sidesteps, stats.crowded), (1, 0, 2));
    step_all(&mut sim, 5 * REST_CHECK_TICKS);
    assert_eq!(points(&sim, &ids), [home; 2]);
    let stats = sim.nav_stats();
    assert_eq!((stats.idle, stats.sidesteps), (1, 0));
    assert!(stats.crowded > 2);
}

/// Ausgewichen wird nur an einen Punkt, zu dem ein Weg führt. Gibt es keinen,
/// bleibt der Agent stehen; das zählt.
#[test]
fn ausweichen_nur_auf_dem_netz() {
    let run = |cut_off: Vec<[i32; 4]>| {
        let backend = StraightBackend {
            cut_off,
            ..Default::default()
        };
        let (mut sim, _, p) = fixture(backend, |_, _| ());
        let (home, ids) = same_standpoint(&p, 2);
        idlers(&mut sim, &p, &ids);
        step_all(&mut sim, 3 * REST_CHECK_TICKS / 2);
        let at = points(&sim, &ids)[1];
        let stats = sim.nav_stats();
        let moved = [at[0] - home[0], at[2] - home[2]];
        (moved, stats.sidesteps, stats.crowded > 0)
    };
    assert_eq!(run(vec![]), ([-500, -500], 1, false));
    // Links hinten ist zu, dann ganz hinten, dann rundum.
    let near = [7_100, 1_100, 7_600, 1_600];
    assert_eq!(run(vec![near]), ([500, -500], 1, false));
    let back = [6_900, 900, 9_100, 1_600];
    assert_eq!(run(vec![back]), ([-500, 500], 1, false));
    assert_eq!(run(no_room().cut_off), ([0, 0], 0, true));
}

/// Steht am Standpunkt schon jemand, geht auch der mit der kleineren `AgentId`
/// vom Slot gleich zu einem freien Ruhepunkt.
#[test]
fn vom_slot_zum_freien_ruhepunkt() {
    let (mut sim, _, p) = fixture(StraightBackend::default(), |_, _| ());
    let (home, ids) = same_standpoint(&p, 2);
    let entities = idlers(&mut sim, &p, &ids);
    let mut at_counter = Body::standing([7_000, 0, 1_000], 18_000, Some(tile(p.bakery)));
    at_counter.at_slot = Some(COUNTER_SLOT);
    sim.world_mut().entity_mut(entities[0]).insert(at_counter);
    step_all(&mut sim, 1);
    let leg = sim.body(ids[0]).unwrap().leg.clone().unwrap();
    assert_eq!(leg.points_mm.last(), Some(&[7_500, 0, 1_500]));
    step_all(&mut sim, 5 * REST_CHECK_TICKS);
    assert_eq!(points(&sim, &ids), [[7_500, 0, 1_500], home]);
    let stats = sim.nav_stats();
    assert_eq!((stats.idle, stats.sidesteps, stats.crowded), (1, 0, 0));
}

/// Der Nächste belegt den Slot, den ein Untätiger gerade frei gemacht hat: Nie
/// stehen zwei Körper auf demselben Punkt.
#[test]
fn zwei_nacheinander_am_slot() {
    let (mut sim, entity, p) = walker();
    let second = AgentId(2);
    let other = sim.spawn_agent(second);
    let known = home_known(&sim);
    sim.place_agent(other, p.bakery, known);
    set_needs(&mut sim, other, &[]);
    quiet(&mut sim, second, other);
    sim.set_full_for_test(second).unwrap();

    go_to_counter(&mut sim, entity);
    finish(&mut sim, entity);
    let counter = Binding::Object(object_id("ai_test", "counter"));
    let who = (second, other);
    let outcome = begin_task_as(&mut sim, who, TEST_BREAKFAST, OBJECT_BINDING, counter);
    assert!(matches!(outcome, BeginOutcome::Interacting { .. }));
    let mut met = false;
    step_smoothly(&mut sim, |s| {
        let theirs = s.body(second).unwrap();
        assert_ne!(body(s).pos_mm, theirs.pos_mm, "{:?}", s.now());
        met |= theirs.at_slot == Some(COUNTER_SLOT);
        met && s.world().get::<CurrentTask>(other).is_none()
    });
}

/// Viele Abbrüche und verweigerte Eintritte an zufälligen Stellen, dazu eine
/// Tür mit weitem Umweg, durch die der Körper bis zu zwei Orte zurückfällt: kein
/// Sprung, kein Abgleich, keine Ersatzstrecke, und die Simulation bleibt gleich.
#[test]
fn zufaellige_stoerungen() {
    let run = |full: bool| {
        let backend = StraightBackend {
            blocked: vec![BED],
            ..Default::default()
        };
        let (mut sim, entity, p) = fixture(backend, |geo, p| {
            let far = [2_000, 0, 25_000];
            let ends = [(Some(p.living), far), (Some(p.street), far)];
            geo.portals[1] = portal(1, EdgeKind::Door, (p.living, p.street), &ends);
        });
        if full {
            sim.set_full_for_test(ID).unwrap();
        }
        let mut state = 1_u64;
        let mut random = |n: u64| {
            state = state.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
            (state >> 33) % n
        };
        let (mut aborts, mut refused) = (0, 0);
        for _ in 0..150 {
            let _ = match random(2) {
                0 => begin(&mut sim, entity, TEST_BREAKFAST, "counter"),
                _ => begin(&mut sim, entity, "bed.sleep", "bed"),
            };
            let locked = random(2) == 0;
            let place = [p.bakery, p.street][random(2) as usize];
            sim.set_place_locked(place, locked);
            let until = sim.now() + random(300);
            let done =
                |s: &SimWorld| s.now() >= until || s.world().get::<CurrentTask>(entity).is_none();
            match full {
                true => step_smoothly(&mut sim, done),
                false => {
                    while !done(&sim) {
                        sim.step();
                    }
                }
            }
            sim.set_place_locked(place, false);
            match sim.world().get::<CurrentTask>(entity) {
                Some(_) => aborts += 1,
                None => refused += 1,
            }
            abort_for_test(sim.world_mut(), entity, AbortReason::Interrupted);
            quiet(&mut sim, ID, entity);
        }
        assert!(aborts > 50 && refused > 10, "{aborts} / {refused}");
        let stats = sim.nav_stats();
        assert_eq!((stats.fallbacks, stats.resyncs), (0, 0));
        assert!(!full || stats.clamped_with_next > 0);
        sim.state_hash_masked()
    };
    assert_eq!(run(true), run(false));
}

/// Zuweisung der Stufen aus Fokus und Zeitfaktor (Issue #120).
mod lod;

/// Räumung um 08:00 mit Körpern in LOD 0 (Issue #55): Ein Mitglied ist daheim,
/// eines mitten auf der Kante zur Bäckerei, eines dort im Joint mit dem Bäcker.
/// `FullCount` sinkt genau um die Entfernten, der Bäcker behält Körper und
/// Stufe, und die Simulation gleicht der ohne Körper.
#[test]
fn move_out_with_bodies() {
    use crate::population::{Household, HouseholdMember, Households, contract_id};
    let household = city_core::HouseholdId(1);
    let (home, walker, buyer) = (ID, AgentId(2), AgentId(3));
    let members = [home, walker, buyer];
    let eight = SimTime::at(0, 8, 0);
    let count = |sim: &SimWorld| sim.world().resource::<FullCount>().0 as usize;

    // Wer von Anfang an einen Körper hat; Hashes ohne LOD 0 je Minute.
    let run = |full: &[AgentId]| {
        let (mut sim, entity, p) = fixture(StraightBackend::default(), |_, _| ());
        let baker = spawn_baker(&mut sim, p.bakery);
        let mut entities = vec![entity];
        for (id, at) in [(walker, p.living), (buyer, p.bakery)] {
            let other = sim.spawn_agent(id);
            let known = home_known(&sim);
            sim.place_agent(other, at, known);
            set_needs(&mut sim, other, &[]);
            quiet(&mut sim, id, other);
            entities.push(other);
        }
        let mut reg = registry();
        reg.load_tasks_str(TASKS).unwrap();
        let terms = crate::rent::contract_terms(&reg, "ai_test", "apt_1").unwrap();
        let world = sim.world_mut();
        for &member in &entities {
            world.entity_mut(member).insert(HouseholdMember(household));
        }
        let flat = Household {
            id: household,
            district: "ai_test".into(),
            unit: "apt_1".into(),
            home: Some(p.living),
            members: members.to_vec(),
        };
        world.resource_mut::<Households>().0.insert(household, flat);
        let mut ledger = world.resource_mut::<crate::economy::Ledger>();
        for account in [
            crate::economy::AccountId::Household(household),
            terms.landlord.clone(),
        ] {
            ledger
                .open_account(account, city_core::Money::from_euros(50), false)
                .unwrap();
        }
        let now = sim.now();
        crate::rent::open_contract(sim.world_mut(), terms, household, false, now).unwrap();
        let contract = contract_id("ai_test", "apt_1");
        assert!(sim.force_eviction_for_test(contract, eight));
        for &id in full {
            sim.set_full_for_test(id).unwrap();
        }

        sim.run_until(SimTime(eight.ticks() - 20), true);
        let counter = Binding::Object(object_id("ai_test", "counter"));
        // Der Weg führt an die Warteschlange, die Theke gehört den beiden anderen.
        let shop = Binding::Place(p.bakery);
        let agent = (walker, entities[1]);
        let outcome = begin_task_as(&mut sim, agent, STAND_IN_LINE, "shop", shop);
        assert!(matches!(outcome, BeginOutcome::Travelling { .. }));
        for agent in [(buyer, entities[2]), (BAKER, baker)] {
            let _ = begin_task_as(&mut sim, agent, HANDOVER, OBJECT_BINDING, counter);
        }
        sim.run_until(eight, true);

        // Unmittelbar vor dem Takt.
        let joints = sim.world().resource::<crate::joint::Joints>();
        let (_, joint) = joints.of_agent(BAKER).expect("an der Theke");
        assert!(joint.ends_at.is_some() && joint.agents().contains(&buyer));
        let on_edge = sim
            .world()
            .get::<CurrentTask>(entities[1])
            .is_some_and(CurrentTask::is_travelling);
        assert!(on_edge);
        assert_eq!(count(&sim), full.len());
        if full.contains(&walker) {
            let body = sim.body(walker).unwrap();
            let leg = body.leg.as_ref().expect("unterwegs");
            assert!(leg.depart < eight && eight < leg.arrive);
            assert!(leg.points_mm.iter().all(|&point| point != body.pos_mm));
        }

        let mut hashes = Vec::new();
        for at in [
            eight + 1,
            eight + 2,
            SimTime::at(0, 8, 1),
            SimTime::at(0, 9, 0),
        ] {
            sim.run_until(at, true);
            hashes.push(sim.state_hash_masked());
            assert_moved_out(&mut sim, household, &members);
            let left = full.iter().filter(|id| !members.contains(id)).count();
            assert_eq!(count(&sim), left);
            let full_baker = full.contains(&BAKER);
            assert_eq!(sim.body(BAKER).is_some(), full_baker);
            let level = sim.lod_level(BAKER).unwrap();
            assert_eq!(level == LodLevel::Full, full_baker);
        }
        let aborts: Vec<_> = sim
            .drain_task_events()
            .into_iter()
            .filter_map(|e| match e.kind {
                TaskEventKind::Aborted(reason) => Some((e.agent, reason)),
                _ => None,
            })
            .collect();
        assert_eq!(
            aborts,
            [
                (walker, AbortReason::MovedOut),
                (buyer, AbortReason::MovedOut),
                (BAKER, AbortReason::PartnerMissing)
            ]
        );
        (sim, hashes)
    };

    let (_, plain) = run(&[]);
    let (_, all) = run(&[home, walker, buyer, BAKER]);
    assert_eq!(all, plain);
    // Ohne den Bäcker bleibt kein Körper übrig: Der Lauf springt wieder.
    let (mut sim, gone) = run(&members);
    assert_eq!(gone, plain);
    let (from, runs) = (sim.now(), sim.schedule_runs());
    sim.run_until(from + SimTime::TICKS_PER_HOUR, true);
    let runs = sim.schedule_runs() - runs;
    assert!(runs < 200, "{runs} Takte in einer Stunde");
}

/// Notiz 0092: Der Punkt vor den Füßen folgt Laufrichtung, Blick am Slot oder Raummitte.
#[test]
fn punkt_vor_den_fuessen() {
    let yaws = [0, 9_000, 18_000, 27_000, -9_000, 4_400, 33_800];
    let ways = [[0, -1], [-1, 0], [0, 1], [1, 0], [1, 0], [-1, -1], [0, -1]];
    assert_eq!(yaws.map(compass), ways);
    assert_eq!(toward([10, 20], [3, 4], 500), [310, 420]);
    assert_eq!(toward([10, 20], [0, 0], 500), [10, 520]);

    let (mut sim, entity, p) = walker();
    let ahead = |sim: &SimWorld| {
        // Unterwegs liegt `pos_mm` nach dem Tick noch einen Schritt zurück.
        let body = body(sim);
        let on_leg = body.leg.as_ref().map(|leg| leg.position(sim.now()));
        let [x, _, z] = on_leg.unwrap_or(body.pos_mm);
        let to = feet_ahead(sim.world(), entity).unwrap();
        [to[0] - x, to[1] - z]
    };
    let near = |way: [i32; 2]| {
        let sum = i64::from(way[0]).pow(2) + i64::from(way[1]).pow(2);
        (sum.isqrt() - i64::from(FEET_AHEAD_MM)).abs() <= 2
    };
    // Untätig: zur Raummitte (2 m, 2 m).
    let at = body(&sim).pos_mm;
    let way = ahead(&sim);
    assert!(near(way), "{way:?}");
    let (to_x, to_z) = (2_000 - at[0], 2_000 - at[2]);
    assert!(way[0] * to_x >= 0 && way[1] * to_z >= 0, "{way:?}");
    // Unterwegs: in Laufrichtung.
    go_to_counter(&mut sim, entity);
    step_all(&mut sim, 20);
    let before = body(&sim).pos_mm;
    let way = ahead(&sim);
    assert!(near(way), "{way:?}");
    sim.step();
    let after = body(&sim).pos_mm;
    let step = [after[0] - before[0], after[2] - before[2]];
    assert!(way[0] * step[0] + way[1] * step[1] > 0, "{way:?}, {step:?}");
    // An der Theke: nach Süden, wie der Slot blickt.
    step_smoothly(&mut sim, |sim| {
        location(sim, entity) == p.bakery && body(sim).at_slot.is_some()
    });
    assert_eq!(ahead(&sim), [0, FEET_AHEAD_MM]);
}

/// Der Körper geht neben den Gegenstand; liegt der woanders oder gar nicht lose, gibt es kein
/// Ziel. Die Simulation merkt davon nichts.
#[test]
fn geht_zum_gegenstand() {
    let (mut sim, entity, p) = walker();
    let item = sim.place_loose_for_test("lemonade_empty", None, p.living, sim.now());
    let hash = sim.state_hash_masked();
    let end = beside_item(sim.world(), ID, p.living, item);
    let Some(LegEnd::Rest(at)) = end else {
        panic!("{end:?}");
    };
    assert_eq!(beside_item(sim.world(), ID, p.bakery, item), None);
    assert_eq!(beside_item(sim.world(), ID, p.living, ItemId(9_999)), None);
    let ItemLocation::Loose { pose, .. } =
        sim.world().resource::<Items>().get(item).unwrap().location
    else {
        unreachable!()
    };
    let [x, z] = point(pose);
    assert!(len_mm([x, 0, z], at) <= FEET_AHEAD_MM as u64 + 2, "{at:?}");
    walk_to_item(sim.world_mut(), ID, entity, item);
    assert_eq!(sim.state_hash_masked(), hash);
    step_smoothly(&mut sim, |sim| body(sim).leg.is_none());
    assert_eq!(body(&sim).pos_mm, at);
}
