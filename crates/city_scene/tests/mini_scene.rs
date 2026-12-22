//! Darstellungsmodell am Mini-Viertel (Entwurf M3 §2.4, PR B Nr. 1–8).
//!
//! Headless wie `city_monitor`/`city_headless`: `Registry::load_dir`,
//! `SimWorld::new` mit Seed 1, `populate_district("mini")`.

use city_content::{AccessContext, Registry};
use city_core::{AgentId, PlaceId, SimTime, Vec3};
use city_nav::EdgeKind;
use city_nav::geometry::NavPlace;
use city_nav::motion::{
    Leg, STANDPOINT_CLEARANCE_M, STANDPOINT_MAX_OFFSET_M, floor_y, place_at, standpoint,
};
use city_scene::{AgentVisual, Scene, SceneLayout, VisualState, scene, scene_time};
use city_sim::scheduler::AgentIndex;
use city_sim::{
    ActiveInteraction, CurrentTask, Identity, Location, PlaceIndex, SimWorld, TaskEventKind,
    TaskPhase,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const DISTRICT: &str = "mini";
const SEED: u64 = 1;
/// Abstand an der Tick-Grenze in Ticks.
const EPS: f64 = 1e-3;

fn registry() -> Registry {
    Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content muss laden und die Validierung bestehen")
}

fn setup() -> (Registry, SimWorld, SceneLayout) {
    let registry = registry();
    let mut sim = SimWorld::new(SEED, &registry);
    sim.populate_district(&registry, DISTRICT).unwrap();
    let layout = SceneLayout::from_registry(&registry, DISTRICT).expect("Viertel `mini`");
    (registry, sim, layout)
}

fn at(registry: &Registry, sim: &SimWorld, layout: &SceneLayout, t: f64) -> Scene {
    scene(sim, registry, DISTRICT, layout, t)
}

fn visual(scene: &Scene, agent: AgentId) -> Option<&AgentVisual> {
    scene.agents.iter().find(|v| v.agent == agent)
}

fn dist(a: Vec3, b: Vec3) -> f32 {
    let (dx, dy, dz) = (b.x - a.x, b.y - a.y, b.z - a.z);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// Abstand von `p` zum Streckenzug des Kantenwegs.
fn dist_to_leg(p: Vec3, leg: &Leg) -> f32 {
    let seg = |a: Vec3, b: Vec3| {
        let ab = Vec3::new(b.x - a.x, b.y - a.y, b.z - a.z);
        let len2 = ab.x * ab.x + ab.y * ab.y + ab.z * ab.z;
        let s = if len2 > 0.0 {
            (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y + (p.z - a.z) * ab.z) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        dist(p, Vec3::new(a.x + ab.x * s, a.y + ab.y * s, a.z + ab.z * s))
    };
    let [a, m, b] = leg.points;
    seg(a, m).min(seg(m, b))
}

/// Unterwegs-Zustand eines Agenten: (Ort, nächster Ort, Ankunft, übrige Orte).
#[derive(Clone, Debug, PartialEq)]
struct Travel {
    from: PlaceId,
    next: PlaceId,
    leg_arrival: SimTime,
    remaining: Vec<PlaceId>,
}

fn travel(sim: &SimWorld, agent: AgentId) -> Option<Travel> {
    let world = sim.world();
    let entity = *world.resource::<AgentIndex>().0.get(&agent)?;
    let from = world.get::<Location>(entity)?.place;
    match &world.get::<CurrentTask>(entity)?.phase {
        TaskPhase::Travelling {
            next,
            leg_arrival,
            remaining,
        } => Some(Travel {
            from,
            next: *next,
            leg_arrival: *leg_arrival,
            remaining: remaining.clone(),
        }),
        _ => None,
    }
}

fn agents(sim: &SimWorld) -> Vec<AgentId> {
    sim.world()
        .resource::<AgentIndex>()
        .0
        .keys()
        .copied()
        .collect()
}

/// Läuft in Stücken von `chunk` Ticks bis `until`, bis `found` einen Wert
/// liefert.
fn scan<T>(
    sim: &mut SimWorld,
    until: SimTime,
    chunk: u64,
    mut found: impl FnMut(&SimWorld) -> Option<T>,
) -> Option<T> {
    while sim.now() < until {
        if let Some(v) = found(sim) {
            return Some(v);
        }
        let target = sim.now() + chunk;
        sim.run_until(target, true);
    }
    None
}

/// Ist die Kante begehbar dargestellt (beide Orte mit Rechteck, keine Tram)?
fn drawn(layout: &SceneLayout, from: PlaceId, to: PlaceId) -> bool {
    layout.place(from).is_some()
        && layout.place(to).is_some()
        && layout
            .edge(from, to)
            .is_some_and(|e| e.kind != EdgeKind::Tram)
}

/// Nr. 1: Über drei Kantenwechsel springt die Kapsel nicht. Verglichen wird
/// so, wie die Brücke auswertet: Zustand bei `now = Ankunft` (Tick noch nicht
/// gerechnet) mit `t → Ankunft⁻` gegen den Zustand nach dem Tick mit
/// `t = Ankunft⁺` ([`scene_time`]).
#[test]
fn leg_position_is_continuous() {
    let (registry, mut sim, layout) = setup();
    let (agent, first) = scan(&mut sim, SimTime::at(2, 0, 0), 20, |sim| {
        agents(sim).into_iter().find_map(|a| {
            let tr = travel(sim, a)?;
            let mut route = vec![tr.from, tr.next];
            route.extend(&tr.remaining);
            (tr.remaining.len() >= 2 && route.windows(2).all(|w| drawn(&layout, w[0], w[1])))
                .then_some((a, tr))
        })
    })
    .expect("ein Agent mit einer Route über mindestens drei Kanten");

    let mut tr = first;
    for edge in 0..3 {
        let arrival = tr.leg_arrival;
        sim.run_until(arrival, true);
        assert_eq!(
            travel(&sim, agent).as_ref(),
            Some(&tr),
            "Kante {edge} unverändert"
        );
        let before = at(&registry, &sim, &layout, scene_time(sim.now(), 1.0 - EPS));
        let before = visual(&before, agent).expect("sichtbar").position;
        // Kurz vor der Ankunft fast am Standpunkt des Zielorts.
        let target = layout.standpoint(agent, tr.next).unwrap();
        assert!(
            dist(before, target) < 0.01,
            "Kante {edge}: {before:?} statt {target:?}"
        );

        sim.run_until(arrival + 1, true);
        let after = at(&registry, &sim, &layout, scene_time(sim.now(), EPS));
        let after = visual(&after, agent).expect("sichtbar");
        assert_eq!(after.place, tr.next, "angekommen");
        let d = dist(before, after.position);
        assert!(d < 0.01, "Kante {edge}: Sprung um {d} m");
        if edge < 2 {
            let next = travel(&sim, agent).expect("weiter unterwegs");
            assert_eq!(next.next, tr.remaining[0]);
            assert_eq!(next.from, tr.next);
            tr = next;
        }
    }
}

/// Zusatz zu Nr. 1: An jeder Tick-Grenze der ersten drei Tage (Mo–Mi)
/// bleiben alle sichtbaren Kapseln stetig. Einzige Ausnahme ist ein Abbruch
/// unterwegs (`InterruptedBy`/`Aborted` im selben Tick): Die Simulation lässt
/// den Agenten am Ausgangsort (`Location`), die Kapsel springt von der Kante
/// auf ihren Standpunkt dort (Notiz 0034, „Folgen“). Mit Seed 1 geschieht
/// das seit #115 einmal (Di 12:38, Bäcker Tobias Becker auf dem Weg zum
/// Personalessen; vor #115 einmal, Mi 07:50); der Test verlangt nur
/// mindestens einen solchen Fall, damit er Änderungen der Wegzeiten
/// übersteht.
#[test]
fn every_capsule_is_continuous_across_ticks() {
    let (registry, mut sim, layout) = setup();
    let end = SimTime::at(3, 0, 0);
    sim.drain_task_events();
    let (mut moved, mut aborted_jumps) = (0_u64, Vec::new());
    while sim.now() < end {
        let before = at(&registry, &sim, &layout, scene_time(sim.now(), 1.0 - EPS));
        sim.step();
        let events = sim.drain_task_events();
        let after = at(&registry, &sim, &layout, scene_time(sim.now(), EPS));
        // Je Agent: Abbruch in diesem Tick?
        let aborted: BTreeSet<AgentId> = events
            .iter()
            .filter(|e| {
                matches!(
                    e.kind,
                    TaskEventKind::Aborted(_) | TaskEventKind::InterruptedBy { .. }
                )
            })
            .map(|e| e.agent)
            .collect();
        for a in &after.agents {
            let Some(b) = visual(&before, a.agent) else {
                continue;
            };
            let d = dist(a.position, b.position);
            if d >= 0.01 {
                assert!(
                    aborted.contains(&a.agent)
                        && matches!(b.state, VisualState::Travelling { .. })
                        && !matches!(a.state, VisualState::Travelling { .. }),
                    "{} bei Tick {}: Sprung um {d} m ({} → {})",
                    a.agent,
                    sim.now().ticks(),
                    b.label,
                    a.label
                );
                // Nach dem Abbruch am Standpunkt des Ausgangsorts.
                assert_eq!(a.place, b.place);
                assert_eq!(Some(a.position), layout.standpoint(a.agent, a.place));
                aborted_jumps.push((sim.now().ticks(), a.agent));
            }
            if a.position != b.position {
                moved += 1;
            }
        }
    }
    assert!(moved > 10_000, "zu wenig Bewegung: {moved}");
    // Die Ausnahme wird wirklich geprüft (mit Seed 1 heute: Tick 263 810).
    assert!(
        !aborted_jumps.is_empty(),
        "kein Abbruch unterwegs in drei Tagen"
    );
}

/// Standpunkte liegen nie auf einer Treppe (Stufen im unteren, Loch im
/// oberen Ort) und nie näher als der Kapselradius daran; geprüft für alle
/// Orte mit den Agenten von `mini` und weiteren IDs. Dafür reicht überall
/// das Feld von ±1,5 m um den Mittelpunkt.
#[test]
fn standpoints_keep_off_the_stairs() {
    let (registry, sim, layout) = setup();
    let def = registry.district(DISTRICT).unwrap();
    let graybox = city_graybox::build(def, registry.district_layout(DISTRICT).unwrap());
    let m = |mm: i32| mm as f32 / 1000.0;
    // Übereinanderliegende Treppen eines Treppenhauses haben dieselbe
    // Grundfläche; sie zählt einmal.
    let mut footprints: BTreeMap<PlaceId, Vec<[f32; 4]>> = BTreeMap::new();
    for st in &graybox.stairs {
        let f = st.footprint;
        let rect = [m(f.x0), m(f.y0), m(f.x1), m(f.y1)];
        for place in [st.lower, st.upper] {
            let list = footprints.entry(place).or_default();
            if !list.contains(&rect) {
                list.push(rect);
            }
        }
    }
    assert_eq!(footprints.len(), 10, "Treppenhäuser und Keller");
    let mut ids = agents(&sim);
    ids.extend((0..500).map(AgentId));
    let r = STANDPOINT_CLEARANCE_M;
    let mut checked = 0;
    for place in layout.places() {
        let c = place.rect.center();
        let stairs = footprints.get(&place.place).map_or(&[][..], Vec::as_slice);
        assert_eq!(place.blocked.len(), stairs.len(), "{}", place.key);
        for &agent in &ids {
            let p = layout.standpoint(agent, place.place).unwrap();
            assert!(place.rect.contains_plan(p, 0.0));
            assert!(
                (p.x - c.x).abs() <= STANDPOINT_MAX_OFFSET_M
                    && (p.z - c.z).abs() <= STANDPOINT_MAX_OFFSET_M,
                "{}: {agent} weicht bis an den Rand aus: {p:?}",
                place.key
            );
            for &[x0, z0, x1, z1] in stairs {
                assert!(
                    p.x <= x0 - r || p.x >= x1 + r || p.z <= z0 - r || p.z >= z1 + r,
                    "{}: {agent} bei {p:?} auf der Treppe",
                    place.key
                );
            }
            if stairs.is_empty() {
                // Ohne Treppe wie die Formel ohne Sperrflächen.
                let open = city_nav::motion::PlaceArea::open(place.place, &place.rect);
                assert_eq!(p, standpoint(agent, open));
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 75 * ids.len());
}

/// Nr. 2: Ab `t = leg_arrival` steht die Kapsel am Standpunkt des Zielorts.
#[test]
fn leg_ends_at_destination() {
    let (registry, mut sim, layout) = setup();
    let found = scan(&mut sim, SimTime::at(2, 0, 0), 60, |sim| {
        agents(sim)
            .into_iter()
            .filter_map(|a| Some((a, travel(sim, a)?)))
            .find(|(_, tr)| drawn(&layout, tr.from, tr.next))
    });
    let (agent, tr) = found.expect("ein Agent unterwegs");
    let target = layout.standpoint(agent, tr.next).unwrap();
    let arrival = tr.leg_arrival.ticks() as f64;
    for t in [arrival, arrival + 0.5, arrival + 100.0] {
        let s = at(&registry, &sim, &layout, t);
        let v = visual(&s, agent).unwrap();
        assert!(dist(v.position, target) < 1e-4, "t = {t}: {:?}", v.position);
        assert!(
            matches!(v.state, VisualState::Travelling { fraction, .. } if fraction == 1.0),
            "{:?}",
            v.state
        );
    }
    // Davor noch nicht.
    let s = at(&registry, &sim, &layout, arrival - 2.0);
    assert!(dist(visual(&s, agent).unwrap().position, target) > 1e-3);
}

/// Nr. 3: Auf einer Treppenkante steigt bzw. fällt `Y` linear und monoton
/// von `floor_a × 3,0` auf `floor_b × 3,0`.
#[test]
fn stairs_change_height_linearly() {
    let (registry, mut sim, layout) = setup();
    let found = scan(&mut sim, SimTime::at(2, 0, 0), 20, |sim| {
        agents(sim)
            .into_iter()
            .filter_map(|a| Some((a, travel(sim, a)?)))
            .find(|(_, tr)| {
                layout
                    .edge(tr.from, tr.next)
                    .is_some_and(|e| e.kind == EdgeKind::Stairs)
            })
    });
    let (agent, tr) = found.expect("ein Agent auf der Treppe");
    let cost = layout.edge(tr.from, tr.next).unwrap().cost_ticks;
    let arrival = tr.leg_arrival.ticks() as f64;
    let depart = arrival - cost as f64;
    let y0 = floor_y(layout.place(tr.from).unwrap().floor);
    let y1 = floor_y(layout.place(tr.next).unwrap().floor);
    assert!((y0 - y1).abs() == 3.0, "benachbarte Stockwerke");
    let n = 40;
    let mut prev = None;
    for i in 0..=n {
        let f = i as f64 / n as f64;
        let s = at(&registry, &sim, &layout, depart + f * cost as f64);
        let v = visual(&s, agent).unwrap();
        let y = v.position.y;
        let expected = y0 + (y1 - y0) * f as f32;
        assert!((y - expected).abs() < 1e-3, "f = {f}: {y} statt {expected}");
        if let Some(p) = prev {
            assert!(if y1 > y0 { y >= p } else { y <= p }, "monoton");
        }
        prev = Some(y);
        // Stockwerk für den Schnitt aus dem Höhenband.
        assert_eq!(v.floor, ((f64::from(y) + 0.001) / 3.0).floor() as i8);
    }
}

/// Nr. 4: Die Kosten jeder Kante von `mini` sind das Minimum über
/// `graph().neighbors` und gleich `PlaceIndex::leg_ticks` der Ausführung;
/// für jede Kante zwischen Orten mit Rechteck kostet das gewählte Portal
/// (`city_nav::motion`) genau so viel.
#[test]
fn edge_cost_matches_execution() {
    let (registry, sim, layout) = setup();
    let content = registry.district_layout(DISTRICT).unwrap();
    let index = sim.world().resource::<PlaceIndex>();
    // Alle Orte entsperrt: `leg_ticks` prüft zuerst `can_enter`; so wird
    // jede Kante verglichen, auch in Wohnungen, Personalräumen und der
    // Notunterkunft.
    let ctx = AccessContext {
        unlocked_places: content.place_ids().values().copied().collect(),
        ..AccessContext::default()
    };
    let graph = content.graph();
    let (mut edges, mut portals) = (0, 0);
    for from in graph.nodes() {
        let targets: BTreeSet<PlaceId> = graph.neighbors(from).iter().map(|e| e.to).collect();
        for to in targets {
            let min = graph
                .neighbors(from)
                .iter()
                .filter(|e| e.to == to)
                .map(|e| e.cost_ticks)
                .min()
                .unwrap();
            assert_eq!(index.leg_ticks(from, to, &ctx), Some(min), "{from} → {to}");
            let edge = layout.edge(from, to).expect("Kante in der Szene");
            assert_eq!(edge.cost_ticks, min);
            edges += 1;
            if edge.kind == EdgeKind::Tram {
                assert!(layout.portal(from, to).is_none());
                continue;
            }
            let portal = layout.portal(from, to).expect("Portal je Ortspaar");
            assert_eq!(
                portal.cost_ticks, min,
                "{from} → {to}, Portal {}",
                portal.index
            );
            assert_eq!(portal.kind, edge.kind);
            portals += 1;
        }
    }
    // Jede gerichtete Kante genau einmal; 83 Portale in mini.ron, davon 3
    // Tram (beide Richtungen). 75 Orte mit Rechteck (Issue #115: Straße in
    // drei, Hof in zwei Abschnitten).
    let def = registry.district(DISTRICT).unwrap();
    assert_eq!(edges, 2 * def.portals.len());
    assert_eq!(portals, 2 * (def.portals.len() - 3));
    assert_eq!(layout.portals().count(), portals);
    assert_eq!(layout.places().count(), 75);
    assert!(layout.findings.is_empty(), "{:?}", layout.findings);
}

/// Nr. 5: Agenten an abstrakten Orten und auf Tram-Kanten sind unsichtbar
/// und zählen in `outside`; jeder Agent ist entweder sichtbar oder draußen.
#[test]
fn tram_and_outside_are_hidden() {
    let (registry, mut sim, layout) = setup();
    let (mut abstract_seen, mut tram_seen) = (0, 0);
    let end = SimTime::at(1, 0, 0);
    while sim.now() < end {
        let s = at(&registry, &sim, &layout, scene_time(sim.now(), 0.5));
        let mut hidden = 0;
        for agent in agents(&sim) {
            let world = sim.world();
            let entity = world.resource::<AgentIndex>().0[&agent];
            let place = world.get::<Location>(entity).unwrap().place;
            let on_tram = travel(&sim, agent).is_some_and(|tr| {
                layout
                    .edge(tr.from, tr.next)
                    .is_some_and(|e| e.kind == EdgeKind::Tram)
            });
            if layout.is_abstract(place) || on_tram {
                hidden += 1;
                if on_tram {
                    tram_seen += 1;
                } else {
                    abstract_seen += 1;
                }
                assert!(visual(&s, agent).is_none(), "{agent} unsichtbar");
            } else {
                assert!(visual(&s, agent).is_some(), "{agent} sichtbar");
            }
        }
        assert_eq!(s.counters.outside, hidden);
        assert_eq!(s.counters.visible + s.counters.outside, agents(&sim).len());
        let target = sim.now() + 60;
        sim.run_until(target, true);
    }
    assert!(
        abstract_seen > 0 && tram_seen > 0,
        "{abstract_seen} / {tram_seen}"
    );
}

/// Nr. 6: Über einen Spieltag liegt jede sichtbare Kapsel im Rechteck ihres
/// Orts oder auf ihrer Kante, und die Liste ist nach `AgentId` sortiert.
#[test]
fn one_day_every_visible_capsule_is_inside() {
    let (registry, mut sim, layout) = setup();
    let end = SimTime::at(1, 0, 0);
    let (mut samples, mut travelling) = (0, 0);
    while sim.now() < end {
        let s = at(&registry, &sim, &layout, scene_time(sim.now(), 0.5));
        assert!(
            s.agents.windows(2).all(|w| w[0].agent < w[1].agent),
            "sortiert"
        );
        assert_eq!(
            s.counters.travelling,
            s.agents
                .iter()
                .filter(|v| matches!(v.state, VisualState::Travelling { .. }))
                .count()
        );
        for v in &s.agents {
            let p = v.position;
            assert!(p.x.is_finite() && p.y.is_finite() && p.z.is_finite() && v.yaw.is_finite());
            assert!((0.0..360.0).contains(&v.yaw), "{}", v.yaw);
            let here = layout.place(v.place).expect("Ort mit Rechteck");
            match v.state {
                VisualState::Travelling { next, .. } => {
                    let leg = layout.leg(v.agent, v.place, next).unwrap();
                    let d = dist_to_leg(p, &leg);
                    assert!(d < 0.01, "{}: {d} m neben der Kante", v.agent);
                    let there = layout.place(next).unwrap();
                    assert!(
                        here.rect.contains_plan(p, 1e-3) || there.rect.contains_plan(p, 1e-3),
                        "{}: {p:?} außerhalb von {} und {}",
                        v.agent,
                        here.key,
                        there.key
                    );
                    assert!(v.label.contains(" · unterwegs → "), "{}", v.label);
                    travelling += 1;
                }
                _ => {
                    assert!(
                        here.rect.contains_plan(p, 0.0),
                        "{}: {p:?} außerhalb von {}",
                        v.agent,
                        here.key
                    );
                    assert_eq!(p.y, floor_y(here.floor));
                    assert_eq!(v.floor, here.floor);
                    assert_eq!(v.building, here.building);
                }
            }
            samples += 1;
        }
        let target = sim.now() + 60;
        sim.run_until(target, true);
    }
    assert!(
        samples > 10_000 && travelling > 100,
        "{samples} / {travelling}"
    );
}

/// Nr. 7: Beim Schlafen lautet die Beschriftung „Vorname · Schlafen“
/// (`Interaction.name` von `bed.sleep`); bei doppeltem Vornamen mit dem
/// Anfangsbuchstaben des Nachnamens („Peter S. · Schlafen“).
#[test]
fn labels_use_interaction_names() {
    let (registry, mut sim, layout) = setup();
    sim.run_until(SimTime::at(1, 2, 0), true);
    let s = at(&registry, &sim, &layout, scene_time(sim.now(), 0.0));
    let world = sim.world();
    let (mut sleepers, mut doubled) = (0, 0);
    for (&agent, &entity) in &world.resource::<AgentIndex>().0 {
        let Some(active) = world.get::<ActiveInteraction>(entity) else {
            continue;
        };
        if active.interaction_id != "bed.sleep" {
            continue;
        }
        let id = world.get::<Identity>(entity).unwrap();
        let same = world
            .resource::<AgentIndex>()
            .0
            .values()
            .filter(|&&e| world.get::<Identity>(e).unwrap().first_name == id.first_name)
            .count();
        let name = if same > 1 {
            format!(
                "{} {}.",
                id.first_name,
                id.last_name.chars().next().unwrap()
            )
        } else {
            id.first_name.clone()
        };
        let v = visual(&s, agent).expect("Schlafende sind sichtbar");
        assert_eq!(v.label, format!("{name} · Schlafen"));
        doubled += usize::from(same > 1);
        assert_eq!(v.state, VisualState::Interacting);
        sleepers += 1;
    }
    assert!(sleepers > 10, "{sleepers} Schlafende");
    // Darunter der Bäcker Peter Schwarz („Peter S.“).
    assert!(doubled >= 1, "{doubled} mit doppeltem Vornamen");
    assert_eq!(s.clock, "Di 02:00");
}

/// Nr. 8: `scene` liest nur; der Hash bleibt gleich.
#[test]
fn scene_does_not_touch_state() {
    let (registry, mut sim, layout) = setup();
    sim.run_until(SimTime::at(1, 5, 0), true);
    let before = sim.state_hash();
    for frac in [0.0, 0.3, 0.99] {
        let s = at(&registry, &sim, &layout, scene_time(sim.now(), frac));
        assert!(!s.agents.is_empty());
    }
    let _ = city_scene::agent_visuals(&sim, &registry, DISTRICT, &layout, 1e12);
    assert_eq!(sim.state_hash(), before);
}

/// Das Gebäude an einem Punkt ist das, das die Simulation für einen Fokus dort
/// nimmt, im ganzen Viertel und rundherum: am Boden jedes Stockwerks, 85 mm
/// darunter (so tief liegen Zellen des Netzes) und auf Augenhöhe.
#[test]
fn gebaeude_wie_simulation() {
    let registry = registry();
    let layout = SceneLayout::from_registry(&registry, DISTRICT).unwrap();
    let geometry = city_graybox::registry_nav_geometry(&registry, DISTRICT).unwrap();
    let district = registry.district_layout(DISTRICT).unwrap();
    let rects = || geometry.places.iter().map(|p| p.rect_mm);
    let low = |k: usize| rects().map(|r| r[k]).min().unwrap() - 1_000;
    let high = |k: usize| rects().map(|r| r[k]).max().unwrap() + 1_000;
    let mut seen = BTreeMap::new();
    for floor in -2..=4 {
        for above in [-85, 0, 1_650] {
            for x in (low(0)..=high(2)).step_by(500) {
                for z in (low(1)..=high(3)).step_by(500) {
                    let at = [x, floor * 3_000 + above, z];
                    let place = place_at(at, geometry.places.iter().map(NavPlace::place_box));
                    let want = place.and_then(|p| district.place_meta(p)?.building_id.as_deref());
                    assert_eq!(layout.building_at(at), want, "{at:?}");
                    *seen.entry((floor, want)).or_insert(0) += 1;
                }
            }
        }
    }
    println!("{seen:?}");
    // Drei Wohnhäuser mit Keller und zwei Obergeschossen, drei Häuser an der
    // Straße.
    let houses: BTreeSet<_> = seen.keys().filter_map(|(_, b)| *b).collect();
    assert_eq!(houses.len(), 6, "{houses:?}");
    assert!(seen.contains_key(&(-1, Some("house_a"))) && seen.contains_key(&(2, Some("house_a"))));
}
