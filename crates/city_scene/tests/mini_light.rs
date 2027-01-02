//! Raumlicht und Ort einer Position im Mini-Viertel (Issue #126), in LOD 2 und
//! mit allen Bewohnern in LOD 0.

use city_content::{AccessRule, LampControl, Registry};
use city_core::{AgentId, PlaceId, SimTime, Vec3};
use city_graybox::{Graybox, RoomDaylight, WallAxis, nav_geometry, room_daylight};
use city_nav_grid::GridBackend;
use city_scene::light::{RoomLight, Viewer, room_lights, sky};
use city_scene::{AgentVisual, Scene, SceneLayout, VisualState, scene, scene_time};
use city_sim::SimWorld;
use city_sim::scheduler::AgentIndex;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

const DISTRICT: &str = "mini";
/// Dienstag.
const DAY: u64 = 1;

struct Mini {
    registry: Registry,
    layout: SceneLayout,
    graybox: Graybox,
    daylight: Vec<RoomDaylight>,
}

impl Mini {
    fn new() -> Self {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let registry = Registry::load_dir(dir).expect("Content muss laden");
        let (def, district) = (
            registry.district(DISTRICT).unwrap(),
            registry.district_layout(DISTRICT).unwrap(),
        );
        let (graybox, furniture) = city_graybox::furnish_registry(&registry, DISTRICT).unwrap();
        let geometry = nav_geometry(def, district, &graybox, &furniture);
        let layout = SceneLayout::new(def, district).with_nav(&geometry, &furniture);
        let (spaces, _) = city_graybox::spaces(def, district);
        let daylight = room_daylight(&spaces, &graybox.windows);
        Self {
            registry,
            layout,
            graybox,
            daylight,
        }
    }

    /// Welt am Dienstag um `hour:minute`, mit Navigation und allen in LOD 2.
    fn sim(&self, hour: u64, minute: u64) -> SimWorld {
        let mut sim = SimWorld::new(1, &self.registry);
        sim.populate_district(&self.registry, DISTRICT).unwrap();
        let geometry = city_graybox::registry_nav_geometry(&self.registry, DISTRICT).unwrap();
        sim.set_nav(Arc::new(GridBackend), geometry).unwrap();
        sim.run_until(SimTime::at(DAY, hour, minute), true);
        sim
    }

    fn scene(&self, sim: &SimWorld) -> Scene {
        let t = scene_time(sim.now(), 0.0);
        scene(sim, &self.registry, DISTRICT, &self.layout, t)
    }

    /// `player` zählt wie ein Bewohner.
    fn lights(&self, scene: &Scene, at: SimTime, player: Option<[i32; 3]>) -> Vec<RoomLight> {
        let viewer = player.map(|foot_mm| Viewer {
            foot_mm,
            by_hand: false,
        });
        self.lights_by(scene, at, viewer, |_| None)
    }

    fn lights_by(
        &self,
        scene: &Scene,
        at: SimTime,
        viewer: Option<Viewer>,
        hand: impl Fn(PlaceId) -> Option<bool>,
    ) -> Vec<RoomLight> {
        room_lights(
            scene,
            &self.layout,
            &self.registry,
            &self.daylight,
            at,
            viewer,
            hand,
        )
    }

    fn lamp(&self, place: PlaceId) -> LampControl {
        let district = self.registry.district_layout(DISTRICT).unwrap();
        district.place_meta(place).unwrap().lamp().unwrap()
    }

    fn place(&self, key: &str) -> PlaceId {
        let district = self.registry.district_layout(DISTRICT).unwrap();
        district.place_id(key).unwrap()
    }

    fn kind(&self, place: PlaceId) -> &str {
        let district = self.registry.district_layout(DISTRICT).unwrap();
        &district.place_meta(place).unwrap().kind
    }

    /// Gehen die Lampen beider Orte zusammen an? Das gilt für alle Stockwerke eines
    /// Treppenhauses.
    fn together(&self, a: PlaceId, b: PlaceId) -> bool {
        let district = self.registry.district_layout(DISTRICT).unwrap();
        let [a, b] = [a, b].map(|p| district.place_meta(p).unwrap());
        let stairs = a.kind == "stairwell" && b.kind == "stairwell";
        a.id == b.id || stairs && a.building_id == b.building_id
    }

    /// Raum, in dessen Rechteck und Stockwerk die Kapsel steht, ohne
    /// `place_at_mm`. Nur für Kapseln, die nicht auf einer Treppe sind.
    fn room_around(&self, v: &AgentVisual) -> Option<PlaceId> {
        let inside = |p: &&city_scene::ScenePlace| {
            let height = v.position.y - 3.0 * f32::from(p.floor);
            p.rect.contains_plan(v.position, 0.0) && height.abs() < 0.05
        };
        let mut hits = self.layout.places().filter(inside);
        let hit = hits.next();
        assert!(hits.next().is_none(), "{} auf einer Kante", v.label);
        hit.map(|p| p.place)
    }
}

fn lit(lights: &[RoomLight], place: PlaceId) -> bool {
    lights.iter().find(|l| l.place == place).unwrap().on
}

fn mm(p: Vec3) -> [i32; 3] {
    [p.x, p.y, p.z].map(|m| (f64::from(m) * 1_000.0).round() as i32)
}

/// Nachts sind Zimmer dunkel, in denen alle schlafen. Mittags brennt Licht in
/// offenen Läden, auch leeren, aber nicht im Wohnzimmer an der Ecke; im Keller,
/// sobald der Spieler dort steht.
#[test]
fn raumlicht_in_mini() {
    let mini = Mini::new();

    let sim = mini.sim(3, 30);
    let night = mini.scene(&sim);
    let lights = mini.lights(&night, sim.now(), None);
    let keys: Vec<PlaceId> = lights.iter().map(|l| l.place).collect();
    assert_eq!(keys.len(), 68);
    assert!(keys.is_sorted());
    let sleeps = |v: &AgentVisual| v.label.ends_with("· Schlafen");
    let in_room = |place| {
        let there = |v: &&AgentVisual| mini.room_around(v) == Some(place);
        night.agents.iter().filter(there).collect::<Vec<_>>()
    };
    let mut sleepers = 0;
    for l in &lights {
        let people = in_room(l.place);
        // Um 03:30 ist es draußen dunkel und jeder Laden zu.
        let awake = people.iter().any(|v| !sleeps(v));
        assert_eq!(l.on, awake, "{}", mini.kind(l.place));
        sleepers += people.iter().filter(|v| sleeps(v)).count();
        for v in people {
            assert_eq!(v.asleep, sleeps(v), "{}", v.label);
        }
    }
    assert!(sleepers > 10, "{sleepers} Schlafende");

    let sim = mini.sim(12, 0);
    let noon = mini.scene(&sim);
    let lights = mini.lights(&noon, sim.now(), None);
    for shop in ["bakery_shop", "kiosk_shop", "agency_office", "food_bank"] {
        assert!(lit(&lights, mini.place(shop)), "{shop}");
    }
    // Offen heißt hell, auch wenn niemand im Viertel ist; am Sonntag ist alles
    // zu. Die Tafel hat nur dienstags, donnerstags und samstags offen.
    let empty = Scene {
        agents: Vec::new(),
        ..noon.clone()
    };
    let on = |day, hour| {
        let lights = mini.lights(&empty, SimTime::at(day, hour, 0), None);
        let on = lights.into_iter().filter(|l| l.on);
        on.map(|l| mini.kind(l.place).to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(on(1, 12), ["estate_agency", "bakery", "food_bank", "kiosk"]);
    assert_eq!(on(2, 12), ["estate_agency", "bakery", "kiosk"]);
    // Dienstagabend die Kneipe samt WC (Notiz 0107), montags ist Ruhetag.
    assert_eq!(on(1, 17), ["kiosk", "pub", "washroom"]);
    assert_eq!(on(1, 22), ["pub", "washroom"]);
    assert_eq!(on(0, 17), ["kiosk"]);
    assert_eq!(on(6, 12), [""; 0]);

    // Der Spieler zählt mit, im Wohnzimmer an der Ecke reicht das Tageslicht.
    let stand = |key: &str| {
        let place = mini.place(key);
        (place, mm(mini.layout.place(place).unwrap().rect.center()))
    };
    for (key, share, hour, want) in [
        ("a_cellar", 0, 12, true),
        ("a_flat_1_living", 723, 12, false),
        ("a_flat_1_living", 723, 6, true),
    ] {
        let (place, foot) = stand(key);
        let at = SimTime::at(DAY, hour, 0);
        let lights = mini.lights(&empty, at, Some(foot));
        let room = lights.iter().find(|l| l.place == place).unwrap();
        assert_eq!((room.share, room.on), (share, want), "{key} {hour} Uhr");
        assert!(!lit(&mini.lights(&empty, at, None), place), "{key} leer");
        // Er steht in genau einem Raum.
        let others = lights.iter().filter(|l| l.on && l.place != place);
        assert_eq!(others.count(), on(DAY, hour).len());
    }
}

/// Wer Schalter selbst bedient, macht nur im Treppenhaus von selbst Licht. In einem Zimmer bleibt die
/// Lampe, wie sie ist, und seine Stellung geht vor, auch gegen Bewohner und Tageslicht.
#[test]
fn der_spieler_schaltet_selbst() {
    let mini = Mini::new();
    let night = SimTime::at(DAY, 5, 0);
    let empty = Scene {
        agents: Vec::new(),
        counters: Default::default(),
        clock: String::new(),
    };
    let at = |key: &str| {
        let place = mini.place(key);
        let foot_mm = mm(mini.layout.place(place).unwrap().rect.center());
        let viewer = |by_hand| Some(Viewer { foot_mm, by_hand });
        (place, viewer(true), viewer(false))
    };
    let find = |lights: Vec<RoomLight>, place| *lights.iter().find(|l| l.place == place).unwrap();
    let (home, hand, resident) = at("a_flat_2_room");
    let l = find(mini.lights_by(&empty, night, hand, |_| None), home);
    assert_eq!((l.on, l.passing, l.attended), (false, false, true));
    let l = find(mini.lights_by(&empty, night, resident, |_| None), home);
    assert_eq!((l.on, l.attended), (true, false));
    for (hour, viewer) in [(5, resident), (12, hand), (5, None)] {
        for on in [false, true] {
            let at = SimTime::at(DAY, hour, 0);
            let set = |p| (p == home).then_some(on);
            let l = find(mini.lights_by(&empty, at, viewer, set), home);
            assert_eq!((l.on, l.passing, l.attended), (on, false, false));
        }
    }
    let (stairs, hand, _) = at("a_stairs_0");
    let l = find(mini.lights_by(&empty, night, hand, |_| None), stairs);
    assert!(l.on && !l.attended);
}

/// Steht jemand auf einem Stockwerk, geht im ganzen Treppenhaus das Licht an, aber weder im
/// Keller noch im Nachbarhaus. Umgekehrt macht der Keller im Treppenhaus keins. Mittags bleiben
/// Stockwerke mit Tageslicht dunkel geschaltet.
#[test]
fn zeitlicht_gilt_fuer_das_ganze_treppenhaus() {
    let mini = Mini::new();
    let empty = Scene {
        agents: Vec::new(),
        counters: Default::default(),
        clock: String::new(),
    };
    let on = |key: &str, hour| {
        let foot = mm(mini.layout.place(mini.place(key)).unwrap().rect.center());
        let at = SimTime::at(DAY, hour, 0);
        let lights = mini.lights(&empty, at, Some(foot)).into_iter();
        lights
            .filter(|l| l.on)
            .map(|l| l.place)
            .collect::<BTreeSet<_>>()
    };
    let keys = |keys: &[&str]| keys.iter().map(|k| mini.place(k)).collect::<BTreeSet<_>>();
    let house_a = keys(&["a_stairs_0", "a_stairs_1", "a_stairs_2"]);
    for floor in ["a_stairs_0", "a_stairs_1", "a_stairs_2"] {
        assert_eq!(on(floor, 5), house_a, "{floor}");
    }
    assert_eq!(on("c_stairs_1", 5), keys(&["c_stairs_0", "c_stairs_1"]));
    assert_eq!(on("a_cellar", 5), keys(&["a_cellar"]));
    for l in mini.lights(&empty, SimTime::at(DAY, 12, 0), None) {
        let bright = l.share >= city_scene::light::LIGHT_BELOW;
        let noon = on("a_stairs_0", 12).contains(&l.place);
        if house_a.contains(&l.place) {
            assert_eq!(noon, !bright, "{} ‰", l.share);
        }
    }
}

/// Öffnungszeiten allein machen keinen Laden: Darf nur Personal in den Kiosk,
/// bleibt er leer dunkel, die Bäckerei nicht.
#[test]
fn laden_ist_oeffentlich() {
    let mini = Mini::new();
    let mut def = mini.registry.district(DISTRICT).unwrap().clone();
    let units = def.buildings.iter_mut().flat_map(|b| &mut b.units);
    let kiosk = units
        .flat_map(|u| &mut u.rooms)
        .find(|r| r.id == "kiosk_shop")
        .unwrap();
    assert!(kiosk.opening_hours.is_some());
    kiosk.access = AccessRule::StaffOnly;
    let mut registry = Registry::default();
    registry.insert_district(def).unwrap();
    let (def, district) = (
        registry.district(DISTRICT).unwrap(),
        registry.district_layout(DISTRICT).unwrap(),
    );
    let layout = SceneLayout::new(def, district);
    let (spaces, _) = city_graybox::spaces(def, district);
    let daylight = room_daylight(&spaces, &mini.graybox.windows);
    let empty = Scene {
        agents: Vec::new(),
        counters: Default::default(),
        clock: String::new(),
    };
    let noon = SimTime::at(DAY, 12, 0);
    let lights = room_lights(&empty, &layout, &registry, &daylight, noon, None, |_| None);
    let on = |key: &str| lit(&lights, district.place_id(key).unwrap());
    assert!(!on("kiosk_shop") && on("bakery_shop"));
}

/// Licht brennt dort, wo jemand steht, nicht dort, woher er kommt: Gesucht wird
/// morgens der erste Moment, in dem einer allein in einem anderen Zimmer steht,
/// als sein `place` sagt, und dieser Ort leer ist. Er will in dieses Zimmer oder geht durchs
/// Treppenhaus.
#[test]
fn licht_folgt_der_position() {
    let mini = Mini::new();
    let mut sim = mini.sim(3, 30);
    let end = SimTime::at(DAY, 7, 0);
    let found = loop {
        assert!(sim.now() < end, "kein solcher Moment bis 07:00");
        let s = mini.scene(&sim);
        let stands: Vec<_> = s
            .agents
            .iter()
            .filter(|v| !v.asleep)
            .map(|v| (v, mini.layout.place_at_mm(mm(v.position))))
            .collect();
        let empty = |place| stands.iter().all(|(_, p)| *p != Some(place));
        let alone = |place| stands.iter().filter(|(_, p)| *p == Some(place)).count() == 1;
        let indoor = |place| mini.daylight.iter().any(|r| r.place == place);
        let hit = stands.iter().find_map(|&(v, here)| {
            let here = here?;
            let lights =
                v.bound_for == Some(here) || indoor(here) && mini.lamp(here) == LampControl::Timer;
            (here != v.place
                && lights
                && alone(here)
                && empty(v.place)
                && !mini.together(here, v.place)
                && indoor(here)
                && indoor(v.place))
            .then(|| (here, v.place, v.label.clone()))
        });
        if let Some(hit) = hit {
            break (hit, s);
        }
        let next = sim.now() + 1;
        sim.run_until(next, true);
    };
    let ((here, from, label), s) = found;
    println!("{} {label}", s.clock);
    assert_eq!(sky(sim.now()).outside, 0);
    let lights = mini.lights(&s, sim.now(), None);
    assert!(lit(&lights, here), "{label}: dunkel, wo er steht");
    assert!(!lit(&lights, from), "{label}: hell, woher er kommt");
}

/// Ein Tag lang, alle zwei Minuten, in LOD 2 und mit allen in LOD 0: Jede
/// Kapsel steht in einem Ort des Viertels, und zwar in dem, woher sie kommt,
/// oder dem nächsten. In LOD 0 darf es selten auch ein Nachbarort sein: Nach
/// einem Abbruch unterwegs steht der Körper noch dort, `place` ist schon wieder
/// der Ausgangsort. Wer in der Außenwelt ist, macht nirgends Licht. Es schläft
/// genau, wer „Schlafen“ im Schild hat: nicht, wer sich ausruht oder erst zum
/// Bett geht.
#[test]
fn jede_kapsel_steht_in_einem_ort() {
    let mini = Mini::new();
    for full in [false, true] {
        let mut sim = mini.sim(3, 30);
        if full {
            let agents = &sim.world().resource::<AgentIndex>().0;
            let agents: Vec<AgentId> = agents.keys().copied().collect();
            for a in agents {
                sim.set_full_for_test(a).unwrap();
            }
        }
        let (mut seen, mut travelling, mut outside) = (0, 0, 0);
        let (mut relaxing, mut to_bedroom, mut next_door, mut passing) = (0, 0, 0, 0);
        while sim.now() < SimTime::at(DAY + 1, 3, 30) {
            let s = mini.scene(&sim);
            assert_eq!(s.counters.full, if full { s.agents.len() } else { 0 });
            outside += s.counters.outside;
            let (mut rooms, mut using) = (BTreeSet::new(), BTreeSet::new());
            for v in s.agents.iter() {
                let here = mini.layout.place_at_mm(mm(v.position));
                let here = here.unwrap_or_else(|| panic!("{} {}: nirgends", s.clock, v.label));
                let near = match v.state {
                    VisualState::Travelling { next, .. } => vec![v.place, next],
                    _ => vec![v.place],
                };
                travelling += usize::from(near.len() == 2);
                if !near.contains(&here) {
                    assert!(
                        full && mini.layout.edge(v.place, here).is_some(),
                        "{} {}: {here:?} statt {near:?}",
                        s.clock,
                        v.label
                    );
                    next_door += 1;
                }
                let sleeps = v.label.ends_with("· Schlafen");
                assert_eq!(v.asleep, sleeps, "{} {}", s.clock, v.label);
                relaxing += usize::from(v.label.ends_with("· Ausruhen"));
                to_bedroom += usize::from(v.label.ends_with("· unterwegs → Schlafzimmer"));
                if !v.asleep {
                    rooms.insert(here);
                    if here == v.bound_for.unwrap_or(v.place) {
                        using.insert(here);
                    }
                }
                seen += 1;
            }
            // Um diese Uhrzeit im Dunkeln und ohne offene Läden wäre genau in
            // den belegten Räumen Licht. Wer nur durch ein Zimmer geht, macht keins, lässt
            // es aber an.
            let midnight = SimTime::at(DAY, 0, 0);
            for l in mini.lights(&s, midnight, None) {
                let present = rooms.contains(&l.place);
                let switched = mini.lamp(l.place) == LampControl::Switch;
                let on = if switched {
                    using.contains(&l.place)
                } else {
                    rooms.iter().any(|&p| mini.together(p, l.place))
                };
                assert_eq!((l.on, l.passing), (on, switched && present), "{}", s.clock);
                passing += usize::from(present && !on);
            }
            let next = sim.now() + 2 * SimTime::TICKS_PER_MINUTE;
            sim.run_until(next, true);
        }
        println!("LOD 0: {full}, {seen} Kapseln, {travelling} unterwegs, {outside} auswärts");
        println!("{relaxing} ruhen aus, {to_bedroom} zum Schlafzimmer, {next_door} im Nachbarort");
        assert!(seen > 10_000 && travelling > 100 && outside > 1_000);
        assert!(relaxing > 0 && to_bedroom > 0 && passing > 0);
        assert!(next_door <= 3, "{next_door} Kapseln im Nachbarort");
    }
}

/// An jeder Tür gehört der Punkt auf der Wandlinie zur Seite mit der größeren
/// Koordinate, 1 mm daneben zur jeweiligen Seite.
#[test]
fn ort_auf_der_tuerlinie() {
    let mini = Mini::new();
    assert_eq!(mini.graybox.openings.len(), 64);
    for o in &mini.graybox.openings {
        let (first, second) = if o.a_first { (o.a, o.b) } else { (o.b, o.a) };
        let mid = (o.edge.from + o.edge.to) / 2;
        for (offset, want) in [(-1, first), (0, second), (1, second)] {
            let across = o.edge.line + offset;
            let y = 3_000 * i32::from(o.floor);
            let foot = match o.edge.axis {
                WallAxis::AlongX => [mid, y, across],
                WallAxis::AlongZ => [across, y, mid],
            };
            let got = mini.layout.place_at_mm(foot);
            assert_eq!(got, Some(want), "{} – {}: {offset} mm", o.a_key, o.b_key);
        }
    }
}

/// Auf jeder Treppe gehört der Fuß zum unteren Ort, auf den Stufen und auf dem
/// Podest, und erst auf den letzten 10 cm zum oberen; im Keller zum Keller.
#[test]
fn ort_auf_treppe_und_podest() {
    let mini = Mini::new();
    let at = |foot| mini.layout.place_at_mm(foot);
    assert_eq!(mini.graybox.stairs.len(), 7);
    for st in &mini.graybox.stairs {
        let name = format!("{} → {}", st.lower_key, st.upper_key);
        let base = 3_000 * i32::from(st.floor);
        let mut steps = 0;
        for b in st.boxes() {
            let mid = |i: usize| (b.min_mm[i] + b.max_mm[i]) / 2;
            let foot = [mid(0), b.max_mm[1], mid(2)];
            assert_eq!(at(foot), Some(st.lower), "{name}: Höhe {}", foot[1] - base);
            steps += 1;
        }
        // Zwei Läufe zu acht Stufen und das Podest.
        assert_eq!(steps, 17, "{name}");
        let f = st.footprint;
        let [x, z] = [(f.x0 + f.x1) / 2, (f.y0 + f.y1) / 2];
        for (y, want) in [
            (-100, st.lower),
            (0, st.lower),
            (2_899, st.lower),
            (2_900, st.upper),
            (3_000, st.upper),
        ] {
            assert_eq!(at([x, base + y, z]), Some(want), "{name}: Höhe {y}");
        }
    }
    let cellar = mini.place("a_cellar");
    let center = mm(mini.layout.place(cellar).unwrap().rect.center());
    assert_eq!(center[1], -3_000);
    assert_eq!(at(center), Some(cellar));
    // Unter dem Keller und über dem Dach ist nichts.
    assert_eq!(at([center[0], -3_101, center[2]]), None);
    assert_eq!(at([center[0], 30_000, center[2]]), None);
}
