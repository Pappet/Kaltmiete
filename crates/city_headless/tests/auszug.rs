//! Auszug mit Koffer in LOD 0 (Issue #206, Notiz 0080): In der Nähe eines Fokus gehen die
//! Ausgezogenen mit einem Körper aus der Wohnung zur Tram, ohne Sprung und ohne Weg durch
//! Wände. Der Ablauf ist derselbe wie ohne Fokus, auch nach dem Laden mitten im Auszug.

use city_content::Registry;
use city_core::{AgentId, Intent, SimTime, Vec3};
use city_headless::{NavMode, RunConfig, build_world};
use city_nav::NavBackend;
use city_sim::body::MAX_MM_PER_TICK;
use city_sim::scheduler::AgentIndex;
use city_sim::{Body, Departures, LoadReport, Location, PlaceIndex, SimWorld};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

const EIGHT: SimTime = SimTime::at(1, 8, 0);

fn registry() -> Registry {
    Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
}

/// `mini` am Dienstag um 08:00, alle Haushalte sind gekündigt.
fn world(registry: &Registry) -> SimWorld {
    let scenario = city_content::ScenarioDef::ad_hoc("mini", 1, 2);
    let config = RunConfig {
        nav: NavMode::Grid,
        ..RunConfig::from_scenario(&scenario)
    };
    let (mut sim, _) = build_world(&config, registry).unwrap();
    let contracts: Vec<_> = sim.contracts().active.keys().copied().collect();
    for contract in contracts {
        assert!(sim.force_eviction_for_test(contract, EIGHT));
    }
    sim.run_until(EIGHT, true);
    sim
}

fn focus(sim: &mut SimWorld, place: &str) {
    let index = sim.world().resource::<PlaceIndex>();
    let meta = index.meta(index.place_id(place).unwrap()).unwrap();
    let (x, z) = meta.rect.unwrap().center_meters();
    let y = f32::from(meta.floor) * city_nav::FLOOR_HEIGHT_METERS as f32;
    let position = Vec3::new(x as f32, y, z as f32);
    sim.push_intent(sim.now(), Intent::SetFocus { position })
        .unwrap();
}

fn bodies(sim: &SimWorld) -> BTreeMap<AgentId, Body> {
    let ids = sim.departures().iter().map(|(id, _)| id);
    ids.filter_map(|id| Some((id, sim.body(id)?.clone())))
        .collect()
}

/// Zwei Fokuspunkte folgen nacheinander: erst Haus A, dann die Haltestelle. Jeder Körper
/// geht höchstens so schnell wie sonst, beginnt dort, wo der Agent war, und hängt nie fest.
#[test]
fn ausgezogene_gehen_mit_koerper_zur_tram() {
    let registry = registry();
    let mut plain = world(&registry);
    let mut sim = world(&registry);
    focus(&mut sim, "a_stairs_1");
    let before: BTreeMap<AgentId, [i32; 3]> = {
        // Mit dem Fokus einen Tick vorher hätte schon der Agent einen Körper.
        sim.run_until(EIGHT + 1, true);
        bodies(&sim).iter().map(|(&id, b)| (id, b.pos_mm)).collect()
    };
    assert!(before.len() >= 4, "nur {} im Haus", before.len());
    plain.run_until(EIGHT + 1, true);

    let mut last = bodies(&sim);
    let (mut walked, mut most) = (0, last.len());
    while !sim.departures().is_empty() {
        if sim.now() == EIGHT + 400 {
            focus(&mut sim, "tram_stop");
        }
        sim.step();
        let now = bodies(&sim);
        for (id, body) in &now {
            let Some(old) = last.get(id) else {
                continue;
            };
            let step2: u64 = (0..3)
                .map(|k| u64::from(body.pos_mm[k].abs_diff(old.pos_mm[k])).pow(2))
                .sum();
            let limit = MAX_MM_PER_TICK + 5;
            assert!(step2 <= limit * limit, "{id} springt um {}", step2.isqrt());
            walked += u64::from(step2 > 0);
        }
        most = most.max(now.len());
        last = now;
        // Orte und Zeiten sind die ohne Fokus. Sein Intent steht im Hash, der Weg nicht.
        plain.run_until(sim.now(), true);
        let way = |d: &Departures| -> Vec<_> {
            d.iter()
                .map(|(id, d)| (id, d.place, d.leg, d.until))
                .collect()
        };
        assert_eq!(way(sim.departures()), way(plain.departures()));
    }
    println!("höchstens {most} Körper, {walked} Schritte");
    assert!(walked > 1_000, "{walked} Schritte");
    let stats = sim.nav_stats();
    assert_eq!((stats.stuck(), stats.displaced), (0, 0), "{stats:?}");
    // Es gibt nur noch die leere Stadt; der letzte Körper ist abgemeldet.
    let runs = sim.schedule_runs();
    sim.push_intent(sim.now(), Intent::SetTimeScale(city_core::TimeScale::X5))
        .unwrap();
    let hour = sim.now() + SimTime::TICKS_PER_HOUR;
    sim.run_until(hour, true);
    assert!(sim.schedule_runs() - runs < 200, "springt nicht mehr");
}

/// Der Körper des Agenten geht auf den Ausgezogenen über: Es gibt keinen Sprung, wenn der
/// Spieler dabei zusieht.
#[test]
fn der_koerper_bleibt_beim_auszug_wo_er_ist() {
    let registry = registry();
    let mut sim = world(&registry);
    // Einen Tick vor dem Auszug gäbe es den Fokus schon; hier hebt ihn der Test.
    let index = &sim.world().resource::<AgentIndex>().0;
    let home: Vec<AgentId> = index
        .iter()
        .filter(|&(_, &e)| {
            let place = sim.world().get::<Location>(e).unwrap().place;
            let index = sim.world().resource::<PlaceIndex>();
            index.meta(place).unwrap().unit_id.is_some()
        })
        .map(|(&id, _)| id)
        .collect();
    let raised: Vec<_> = home
        .into_iter()
        .filter(|&id| sim.set_full_for_test(id).is_ok())
        .collect();
    let old: Vec<_> = raised
        .iter()
        .map(|&id| sim.body(id).unwrap().pos_mm)
        .collect();
    assert!(raised.len() >= 4);
    sim.step();
    for (&id, old) in raised.iter().zip(old) {
        assert_eq!(sim.body(id).unwrap().pos_mm, old, "{id}");
        assert!(sim.departures().get(id).is_some());
    }
}

/// Gespeichert, während Körper unterwegs sind: Mit derselben Navigation geht es bitgleich
/// weiter, ohne sie nur mit denselben Orten und Zeiten.
#[test]
fn speichern_mitten_im_auszug() {
    let registry = registry();
    let mut sim = world(&registry);
    focus(&mut sim, "a_stairs_1");
    let bytes = |sim: &SimWorld| rmp_serde::to_vec_named(&sim.snapshot()).unwrap();
    for ticks in [1, 150, 333, 700] {
        sim.run_until(EIGHT + ticks, true);
        let saved = bytes(&sim);
        assert!(!bodies(&sim).is_empty(), "nach {ticks} Ticks ohne Körper");
        let nav = || {
            let geometry = city_graybox::registry_nav_geometry(&registry, "mini").unwrap();
            let backend: Arc<dyn NavBackend> = Arc::new(city_nav_grid::GridBackend);
            (backend, geometry)
        };
        let load = |nav| {
            let state = rmp_serde::from_slice(&saved).unwrap();
            SimWorld::restore(state, &registry, nav).unwrap()
        };
        let (mut loaded, report) = load(Some(nav()));
        assert_eq!(report, LoadReport::default());
        assert_eq!(bytes(&loaded), saved);
        let (mut bare, _) = load(None);
        assert!(bodies(&bare).is_empty());
        for more in [90, 1_000] {
            let mut on = SimWorld::restore(
                rmp_serde::from_slice(&saved).unwrap(),
                &registry,
                Some(nav()),
            )
            .unwrap()
            .0;
            let at = EIGHT + ticks + more;
            on.run_until(at, false);
            loaded.run_until(at, true);
            bare.run_until(at, true);
            assert_eq!(bytes(&loaded), bytes(&on));
            assert_eq!(loaded.state_hash_masked(), bare.state_hash_masked());
        }
        // Und dasselbe wie der Lauf ohne Pause.
        if ticks == 700 {
            sim.run_until(EIGHT + 1_700, true);
            assert_eq!(bytes(&loaded), bytes(&sim));
        }
    }
}
