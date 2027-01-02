//! Ausgezogene in der Szene (Issue #206): Sie stehen mit Koffer im Bild, von der Wohnung bis
//! zur Haltestelle, und verschwinden erst dort.

use city_content::Registry;
use city_core::{AgentId, SimTime};
use city_scene::{SceneLayout, VisualState, agent_lines, path_ahead, scene, scene_time};
use city_sim::scheduler::AgentIndex;
use city_sim::{Location, PlaceIndex, SimWorld, contract_id};
use std::path::Path;

const DISTRICT: &str = "mini";
const EIGHT: SimTime = SimTime::at(1, 8, 0);
/// Zwei Bewohner. Beide sind um acht zu Hause und gehen gemeinsam los.
const UNIT: &str = "a_flat_6";

#[test]
fn ausgezogene_sind_mit_koffer_zu_sehen() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let registry = Registry::load_dir(content).unwrap();
    let layout = SceneLayout::from_registry(&registry, DISTRICT).unwrap();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, DISTRICT).unwrap();
    assert!(sim.force_eviction_for_test(contract_id(DISTRICT, UNIT), EIGHT));
    sim.run_until(EIGHT, true);
    let draw = |sim: &SimWorld| {
        let t = scene_time(sim.now(), 0.5);
        (scene(sim, &registry, DISTRICT, &layout, t), t)
    };
    let (before, _) = draw(&sim);
    assert!(before.agents.iter().all(|v| !v.luggage));
    let world = sim.world();
    let home = |id: &AgentId| {
        let entity = world.resource::<AgentIndex>().0[id];
        let place = world.get::<Location>(entity).unwrap().place;
        let meta = world.resource::<PlaceIndex>().meta(place).unwrap();
        meta.unit_id.as_deref() == Some(UNIT)
    };
    let index = &world.resource::<AgentIndex>().0;
    let id = *index.keys().find(|id| home(id)).unwrap();
    let old = before.agents.iter().find(|v| v.agent == id).unwrap();

    sim.step();
    assert_eq!(sim.departures().iter().count(), 2);
    let (mut frames, mut last) = (0, None);
    let stop = layout.places().find(|p| p.key == "tram_stop").unwrap();
    while sim.departures().get(id).is_some() {
        let (scene, t) = draw(&sim);
        let ids: Vec<_> = scene.agents.iter().map(|v| v.agent).collect();
        assert!(ids.is_sorted(), "{ids:?}");
        let v = scene.agents.iter().find(|v| v.agent == id).unwrap();
        // Dieselbe Person, jetzt mit Koffer. Um den Rest des Viertels ändert sich nichts.
        assert_eq!((v.color, v.gender), (old.color, old.gender));
        let name = old.label.split(" · ").next().unwrap();
        assert_eq!(v.label, format!("{name} · zieht aus"));
        let with_luggage = scene.agents.iter().filter(|v| v.luggage);
        let leaving = sim.departures().iter().map(|(id, _)| id);
        assert!(with_luggage.map(|v| v.agent).eq(leaving));
        assert!(v.luggage && !v.asleep && v.action.is_none());
        assert!(matches!(v.state, VisualState::Travelling { .. }));
        assert_eq!(v.bound_for, Some(stop.place));
        assert!(!path_ahead(&sim, &layout, v, t).walked.is_empty());
        let lines = agent_lines(&sim, &registry, &layout, id).unwrap();
        assert_eq!(lines[1], "zieht aus · spätestens fort um 08:30:00");
        assert!(lines[2].ends_with("Ziel Haltestelle"), "{}", lines[2]);
        last = Some(v.position);
        frames += 1;
        sim.step();
    }
    assert!(frames > 100, "nur {frames} Ticks zu sehen");
    let end = last.unwrap();
    assert!(stop.rect.contains_plan(end, 0.01), "zuletzt bei {end:?}");
    assert!(draw(&sim).0.agents.iter().all(|v| v.agent != id));
}
