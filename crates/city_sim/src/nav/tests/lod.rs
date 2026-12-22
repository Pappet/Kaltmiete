use super::*;
use crate::nav::lod::{LOD0_BUDGET, LOD0_RADIUS_MM, lod0_active, promote};
use city_core::{Intent, TimeScale, Vec3};
use city_nav::geometry::leg_point_mm;
use std::collections::BTreeSet;

/// In der Bäckerei, in Augenhöhe. Wohnung und Bäckerei liegen im selben Haus.
const IN_SHOP: [i32; 3] = [8_000, 1_650, 2_000];
/// Fern von allem, draußen.
const FAR: [i32; 3] = [500_000, 0, 500_000];

fn push(sim: &mut SimWorld, intent: Intent) {
    sim.push_intent(sim.now(), intent).unwrap();
}

fn focus(sim: &mut SimWorld, at: [i32; 3]) {
    let position = mm_to_world(at);
    push(sim, Intent::SetFocus { position });
}

fn pose(sim: &mut SimWorld, position: Vec3) {
    let (yaw, pitch) = (0.0, 0.0);
    push(
        sim,
        Intent::PlayerPose {
            position,
            yaw,
            pitch,
        },
    );
}

fn scale(sim: &mut SimWorld, scale: TimeScale) {
    push(sim, Intent::SetTimeScale(scale));
}

fn is_full(sim: &SimWorld, id: AgentId) -> bool {
    let full = sim.lod_level(id) == Some(LodLevel::Full);
    assert_eq!(full, sim.body(id).is_some(), "Stufe und Körper von {id}");
    full
}

fn count(sim: &SimWorld) -> u32 {
    sim.world().resource::<FullCount>().0
}

fn town() -> (SimWorld, Entity, Places) {
    let backend = StraightBackend {
        blocked: vec![BED],
        ..Default::default()
    };
    fixture(backend, |_, _| ())
}

/// Setzt den Agenten untätig nach `place`.
fn settle(sim: &mut SimWorld, id: AgentId, entity: Entity, place: PlaceId) {
    let known = home_known(sim);
    sim.place_agent(entity, place, known);
    quiet(sim, id, entity);
}

/// Draußen beginnt LOD 0 bei 35 m und endet erst über 45 m.
#[test]
fn hysterese_35_45() {
    let (mut sim, entity, p) = town();
    settle(&mut sim, ID, entity, p.street);
    let at = standpoint(&sim, p.street);
    for (distance, want) in [
        (35_001, false),
        (34_999, true),
        (40_000, true),
        (45_000, true),
        (45_001, false),
        (40_000, false),
        (35_000, true),
    ] {
        focus(&mut sim, [at[0] + distance, 7_000, at[2]]);
        sim.step();
        assert_eq!(is_full(&sim, ID), want, "{distance} mm");
    }
    let stats = sim.lod_stats();
    assert_eq!((stats.promotions, stats.demotions), (2, 1));
    assert_eq!((stats.full_ticks, stats.promoted_en_route), (4, 0));
    assert_eq!(sim.nav_stats(), NavStats::default());
}

/// Ein Haus wechselt, wenn ein Fokus es betritt, nicht schon davor. Pose und
/// Fokus gelten beide, bis sie ersetzt werden.
#[test]
fn gebaeude_und_zwei_fokuspunkte() {
    let (mut sim, _, p) = town();
    let outside = AgentId(2);
    let other = sim.spawn_agent(outside);
    settle(&mut sim, outside, other, p.street);
    let levels = |sim: &mut SimWorld| {
        sim.step();
        [is_full(sim, ID), is_full(sim, outside)]
    };
    assert_eq!(levels(&mut sim), [false, false]);
    // Vor der Haustür: nur, wer draußen ist.
    focus(&mut sim, [2_000, 1_650, 4_000]);
    assert_eq!(levels(&mut sim), [false, true]);
    focus(&mut sim, IN_SHOP);
    assert_eq!(levels(&mut sim), [true, true]);
    // Über dem Haus ist draußen.
    focus(&mut sim, [8_000, 20_000, 2_000]);
    assert_eq!(levels(&mut sim), [false, true]);

    pose(&mut sim, mm_to_world(IN_SHOP));
    focus(&mut sim, FAR);
    assert_eq!(levels(&mut sim), [true, true]);
    pose(&mut sim, mm_to_world(FAR));
    assert_eq!(levels(&mut sim), [false, false]);
    focus(&mut sim, IN_SHOP);
    assert_eq!(levels(&mut sim), [true, true]);
}

/// 90 Geeignete: Die 80 nächsten bekommen LOD 0, bei gleichem Abstand die mit
/// der kleineren `AgentId`. Gehaltene zählen nicht.
#[test]
fn budget_80() {
    let (mut sim, entity, p) = town();
    settle(&mut sim, ID, entity, p.street);
    sim.set_full_for_test(ID).unwrap();
    let ids: Vec<AgentId> = (10..100).map(AgentId).collect();
    for &id in &ids {
        let agent = sim.spawn_agent(id);
        settle(&mut sim, id, agent, p.street);
    }
    let place = sim.world().resource::<Nav>().geometry.place(p.street);
    let points: Vec<_> = {
        let place = place.unwrap();
        ids.iter()
            .map(|&id| (standpoint_mm(id, place), id))
            .collect()
    };
    // Ein Fokus, bei dem die Grenze zwischen zwei gleich weit Entfernten liegt.
    let ranked = |x: i32| {
        let mut ranked: Vec<_> = points
            .iter()
            .map(|&([px, _, pz], id)| {
                let (dx, dz) = (i64::from(px - x), i64::from(pz - 5_500));
                (dx * dx + dz * dz, id)
            })
            .collect();
        ranked.sort_unstable();
        ranked
    };
    let x = (0..40)
        .map(|k| 250 * k)
        .find(|&x| {
            let r = ranked(x);
            r[LOD0_BUDGET - 1].0 == r[LOD0_BUDGET].0
        })
        .expect("Gleichstand an der Grenze");
    focus(&mut sim, [x, 0, 5_500]);
    sim.step();
    let want: BTreeSet<AgentId> = ranked(x)[..LOD0_BUDGET].iter().map(|r| r.1).collect();
    let got: BTreeSet<AgentId> = ids
        .iter()
        .copied()
        .filter(|&id| is_full(&sim, id))
        .collect();
    assert_eq!(got, want);
    assert!(is_full(&sim, ID));
    assert_eq!(count(&sim), 81);
    assert_eq!(sim.lod_stats().over_budget, 10);
    sim.step();
    assert_eq!(sim.lod_stats().over_budget, 20);
    assert_eq!(sim.lod_stats().promotions, 81);
}

/// Der Agent geht in den Umkreis hinein, ohne dass in diesem Tick etwas
/// anderes ansteht: Der Lauf mit Sprung hebt ihn im selben Tick wie der volle.
#[test]
fn radius_ohne_ereignis() {
    let start = || {
        let (mut sim, entity, p) = town();
        let depart = sim.now();
        let cost = go_to_counter(&mut sim, entity) - depart;
        // Punkt des Reisenden in der Mitte der Kante; der Fokus liegt genau
        // 35 m weiter in Laufrichtung.
        let geo = &sim.world().resource::<Nav>().geometry;
        let ends = (geo.place(p.living).unwrap(), geo.place(p.street).unwrap());
        let portal = geo.portal_between(p.living, p.street).unwrap();
        let enters = cost * 3 / 4;
        let at = |elapsed| leg_point_mm(ID, ends.0, ends.1, portal, elapsed, cost).0;
        let [x, _, z] = at(enters);
        assert!(at(enters - 1)[2] < z);
        focus(&mut sim, [x, 0, z + LOD0_RADIUS_MM as i32]);
        (sim, depart + enters, depart + cost)
    };
    let (mut full, enters, arrival) = start();
    let (mut fast, ..) = start();
    full.run_until(enters, false);
    fast.run_until(enters, true);
    assert_eq!(full.state_hash(), fast.state_hash());
    assert!(!is_full(&fast, ID) && lod0_active(fast.world()));
    // Ohne LOD 0 wäre dieser Tick übersprungen worden.
    assert!(fast.next_due_tick(enters) > enters);
    assert_eq!(fast.next_event_tick(enters), enters);
    full.run_until(enters + 1, false);
    fast.run_until(enters + 1, true);
    assert!(is_full(&full, ID) && is_full(&fast, ID));
    while full.now() < arrival + 20 {
        let until = full.now() + 9;
        full.run_until(until, false);
        fast.run_until(until, true);
        assert_eq!(full.state_hash(), fast.state_hash(), "{until:?}");
    }
    assert_eq!(fast.lod_stats().promoted_en_route, 1);
}

/// Bei 5× gibt es keine Körper, und die Simulation springt wieder; ebenso ohne
/// Navigation oder ohne Fokus. Zurück bei 1× kommen die Körper wieder.
#[test]
fn fuenffach_ohne_lod0() {
    let (mut sim, _, _) = town();
    sim.step();
    assert!(!lod0_active(sim.world()));
    assert!(sim.next_event_tick(sim.now()) > sim.now());

    focus(&mut sim, IN_SHOP);
    sim.step();
    assert!(is_full(&sim, ID));
    let far = |sim: &SimWorld| sim.now() + SimTime::TICKS_PER_HOUR;
    scale(&mut sim, TimeScale::X5);
    sim.step();
    assert!(!is_full(&sim, ID));
    assert_eq!(count(&sim), 0);
    let runs = sim.schedule_runs();
    sim.run_until(far(&sim), true);
    assert!(sim.schedule_runs() - runs < 50);
    assert_eq!(sim.lod_stats().full_ticks, 1);

    scale(&mut sim, TimeScale::X1);
    let runs = sim.schedule_runs();
    sim.run_until(far(&sim), true);
    assert!(is_full(&sim, ID));
    assert_eq!(sim.schedule_runs() - runs, SimTime::TICKS_PER_HOUR);
    let stats = sim.lod_stats();
    assert_eq!((stats.promotions, stats.demotions), (2, 1));

    let (mut sim, _, _) = town();
    sim.world_mut().remove_resource::<Nav>();
    focus(&mut sim, IN_SHOP);
    sim.run_until(far(&sim), true);
    assert!(sim.schedule_runs() < 200, "{}", sim.schedule_runs());
    assert!(!is_full(&sim, ID));
}

/// Auf jeder Kante mehrmals ab und wieder auf: Orte und Ankünfte sind die des
/// Laufs ohne Navigation, der maskierte Hash auch, und der Körper kommt an.
#[test]
fn abstufen_aufstufen_unterwegs() {
    let run = |nav: bool| {
        let (mut sim, entity, _) = town();
        if !nav {
            sim.world_mut().remove_resource::<Nav>();
        }
        focus(&mut sim, IN_SHOP);
        go_to_counter(&mut sim, entity);
        let start = sim.now();
        let mut trace = Vec::new();
        let mut back = false;
        while sim.now() < start + SimTime::TICKS_PER_HOUR {
            let elapsed = sim.now() - start;
            match elapsed % 25 {
                10 => scale(&mut sim, TimeScale::X5),
                15 => scale(&mut sim, TimeScale::X1),
                _ => {}
            }
            // Nach dem Frühstück zurück ins Bett.
            if !back && sim.world().get::<CurrentTask>(entity).is_none() {
                back = true;
                set_needs(&mut sim, entity, &[("energy", 5.0)]);
                let _ = begin(&mut sim, entity, "bed.sleep", "bed");
            }
            sim.step();
            let phase = sim.world().get::<CurrentTask>(entity).map(|t| &t.phase);
            let leg_arrival = match phase {
                Some(TaskPhase::Travelling { leg_arrival, .. }) => Some(*leg_arrival),
                _ => None,
            };
            trace.push((location(&sim, entity), leg_arrival));
            if elapsed % 97 == 0 {
                let hash = if nav {
                    sim.state_hash_masked()
                } else {
                    sim.state_hash()
                };
                trace.push((PlaceId(0), Some(SimTime(hash))));
            }
        }
        assert!(back);
        (trace, sim)
    };
    let (with, sim) = run(true);
    let (without, plain) = run(false);
    assert!(with == without, "Ablauf weicht von LOD 2 ab");
    assert_eq!(plain.lod_stats(), LodStats::default());
    let stats = sim.lod_stats();
    // Vier Kanten, jede dauert mindestens 60 Ticks.
    assert!(stats.promoted_en_route >= 8, "{stats:?}");
    let nav = sim.nav_stats();
    assert_eq!((nav.resyncs, nav.fallbacks), (0, 0), "{nav:?}");
    assert_eq!(body(&sim).at_slot, Some(BED_SLOT));
}

/// Aufstufen im Tick der Ankunft und einen davor: gleicher Verlauf, und der
/// Körper kommt noch am Slot an.
#[test]
fn aufstufen_am_ankunftstick() {
    for before in [0, 1] {
        let run = |nav: bool| {
            let (mut sim, entity, p) = town();
            if !nav {
                sim.world_mut().remove_resource::<Nav>();
            }
            focus(&mut sim, IN_SHOP);
            scale(&mut sim, TimeScale::X5);
            go_to_counter(&mut sim, entity);
            while location(&sim, entity) != p.street {
                sim.step();
            }
            let task = sim.world().get::<CurrentTask>(entity).unwrap();
            let TaskPhase::Travelling { leg_arrival, .. } = task.phase else {
                panic!("nicht unterwegs");
            };
            sim.push_intent(
                SimTime(leg_arrival.ticks() - before),
                Intent::SetTimeScale(TimeScale::X1),
            )
            .unwrap();
            while sim.now() <= leg_arrival {
                sim.step();
            }
            assert_eq!(location(&sim, entity), p.bakery);
            if nav {
                assert_eq!(sim.lod_stats().promoted_en_route, 1);
                let at = body(&sim);
                assert_eq!(at.leg.unwrap().end_slot, Some(COUNTER_SLOT));
                step_smoothly(&mut sim, |s| body(s).at_slot == Some(COUNTER_SLOT));
                let stats = sim.nav_stats();
                assert_eq!((stats.resyncs, stats.fallbacks), (0, 0));
            }
            sim.run_until(SimTime::at(0, 9, 0), true);
            sim.state_hash_masked()
        };
        assert_eq!(run(true), run(false), "{before} Ticks vorher");
    }
}

/// Schlafend, in der Schlange und beim Warten auf den Mitakteur entsteht der
/// Körper am Slot, mit dessen Blick; die Interaktion läuft weiter.
#[test]
fn aufstufen_in_interaktion() {
    let check = |sim: &mut SimWorld, slot: u32, point: [i32; 3], yaw: i32| {
        let entity = sim.world().resource::<crate::scheduler::AgentIndex>().0[&ID];
        let ends = |sim: &SimWorld| {
            let active = sim.world().get::<ActiveInteraction>(entity);
            active.map(|a| a.ends_at)
        };
        let before = ends(sim);
        focus(sim, IN_SHOP);
        sim.step();
        let at = body(sim);
        assert_eq!((at.pos_mm, at.yaw_cdeg), (point, yaw));
        assert_eq!((at.at_slot, at.leg), (Some(slot), None));
        assert_eq!(ends(sim), before);
        assert_eq!(sim.lod_stats().promoted_en_route, 0);
        before
    };
    let (mut sim, entity, _) = town();
    set_needs(&mut sim, entity, &[("energy", 5.0)]);
    let _ = begin(&mut sim, entity, "bed.sleep", "bed");
    assert!(check(&mut sim, BED_SLOT, [600, 0, 1_000], 9_000).is_some());

    let (mut sim, entity, p) = town();
    spawn_baker(&mut sim, p.bakery);
    queue_up(&mut sim, AgentId(2), p.bakery);
    settle(&mut sim, ID, entity, p.bakery);
    let shop = Binding::Place(p.bakery);
    let outcome = begin_task_as(&mut sim, (ID, entity), STAND_IN_LINE, "shop", shop);
    assert!(matches!(outcome, BeginOutcome::Queued { .. }));
    assert_eq!(check(&mut sim, W1 + 1, [8_500, 0, 1_000], 18_000), None);

    let (mut sim, entity, p) = town();
    spawn_baker(&mut sim, p.bakery);
    settle(&mut sim, ID, entity, p.bakery);
    let outcome = begin(&mut sim, entity, HANDOVER, "counter");
    assert!(matches!(outcome, BeginOutcome::AwaitingPartners { .. }));
    assert_eq!(
        check(&mut sim, COUNTER_SLOT, [7_000, 0, 1_000], 18_000),
        None
    );
}

/// Auf einer Kante ohne Körperweg (Tram) und an einem Ort ohne Kachel bleibt es
/// bei LOD 2, danach kommt der Körper wieder.
#[test]
fn ohne_koerperweg_bleibt_lod2() {
    let (mut sim, entity, p) = fixture(StraightBackend::default(), |geo, _| {
        geo.portals[2].points.clear();
    });
    focus(&mut sim, IN_SHOP);
    go_to_counter(&mut sim, entity);
    while location(&sim, entity) == p.living {
        sim.step();
        assert!(is_full(&sim, ID));
    }
    sim.step();
    while location(&sim, entity) == p.street {
        assert!(!is_full(&sim, ID));
        let refused = promote(sim.world_mut(), ID, entity);
        assert_eq!(refused, Err(LodError::NoPath));
        sim.step();
    }
    sim.step();
    assert_eq!(body(&sim).at_slot, Some(COUNTER_SLOT));
    let stats = sim.lod_stats();
    assert_eq!((stats.promotions, stats.demotions), (2, 1));

    let (mut sim, _, _) = fixture(StraightBackend::default(), |geo, p| {
        geo.places.retain(|q| q.place != p.living);
    });
    focus(&mut sim, IN_SHOP);
    sim.step();
    assert!(!is_full(&sim, ID));
}

/// Die Portalposition muss wie alle Punkte im verlustfreien Bereich liegen.
#[test]
fn portalposition_im_bereich() {
    let (mut sim, _, p) = town();
    let mut geo = geometry(&p);
    geo.portals[1].plan_mm = Some([0, -MAX_COORD_MM - 1]);
    let result = sim.set_nav(Arc::new(StraightBackend::default()), geo);
    assert!(matches!(result, Err(NavSetupError::OutOfRange { .. })));
}
