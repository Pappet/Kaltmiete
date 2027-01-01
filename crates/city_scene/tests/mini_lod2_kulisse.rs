//! Untätige in LOD 2 stehen neben Möbeln und Kulisse, nicht darin (Notiz 0090).

use city_content::Registry;
use city_core::SimTime;
use city_core::geom::world_to_mm;
use city_graybox::{PlanRect, nav_geometry};
use city_nav::motion::standpoint;
use city_nav_grid::GridBackend;
use city_scene::{SceneLayout, VisualState, scene, scene_time};
use city_sim::SimWorld;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

const DISTRICT: &str = "mini";

/// Eine Woche, jede Minute, das ganze Viertel: Wer keinen Platz an einem Möbel hat
/// und nicht geht, steht mit dem ganzen Radius neben allem, was im Weg ist. Gegenprobe: Am
/// Standpunkt der Simulation, wo die Ansicht sie früher zeigte, stünden etliche zu nah.
#[test]
fn niemand_steht_in_kulisse() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let registry = Registry::load_dir(dir).expect("Content");
    let (gb, furn) = city_graybox::furnish_registry(&registry, DISTRICT).unwrap();
    let district = registry.district_layout(DISTRICT).unwrap();
    let def = registry.district(DISTRICT).unwrap();
    let geometry = nav_geometry(def, district, &gb, &furn);
    let layout = SceneLayout::from_registry(&registry, DISTRICT)
        .unwrap()
        .with_nav(&geometry, &furn);
    let furniture = furn.placements.iter();
    let furniture = furniture.filter_map(|p| Some((p.place, &p.object, p.footprint?)));
    let decor = furn.decor.iter().filter(|d| d.blocks);
    let solid: Vec<_> = furniture
        .chain(decor.map(|d| (d.place, &d.key, d.way)))
        .collect();
    let radius = (geometry.agent.radius * 1_000.0).round() as i32;
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, DISTRICT).unwrap();
    sim.set_nav(Arc::new(GridBackend), geometry).unwrap();

    let within = |r: &PlanRect, [x, _, z]: [i32; 3]| x > r.x0 && x < r.x1 && z > r.y0 && z < r.y1;
    let (mut standing, mut before, mut far) = (0, BTreeMap::new(), 0.0_f32);
    for day in 0..7 {
        for minute in 0..24 * 60 {
            let now = SimTime::at(day, 0, 0) + minute * SimTime::TICKS_PER_MINUTE;
            sim.run_until(now, true);
            let t = scene_time(sim.now(), 0.5);
            let shown = scene(&sim, &registry, DISTRICT, &layout, t);
            assert_eq!(shown.counters.full, 0, "alle in LOD 2");
            for v in &shown.agents {
                if matches!(v.state, VisualState::Travelling { .. })
                    || sim.resting_body(v.agent).is_some()
                {
                    continue;
                }
                standing += 1;
                let home = standpoint(v.agent, layout.place(v.place).unwrap().area());
                far = far.max((home.x - v.position.x).hypot(home.z - v.position.z));
                for (_, what, rect) in solid.iter().filter(|(place, ..)| *place == v.place) {
                    let at = world_to_mm(v.position);
                    let what = format!("{} in {what}", v.label);
                    assert!(!within(&rect.grow(radius), at), "{what} um {}", shown.clock);
                    if within(&rect.grow(radius), world_to_mm(home)) {
                        *before.entry(what).or_insert(0) += 1;
                    }
                }
            }
        }
    }
    println!("{standing} Mal stand jemand, höchstens {far:.2} m neben dem Standpunkt");
    println!("Am Standpunkt zu nah an {before:#?} (Minuten)");
    assert!(standing > 20_000 && before.len() > 10);
    assert!(far < 1.5, "{far}");
}
