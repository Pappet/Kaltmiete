//! Untätige in LOD 2 stehen neben Möbeln und Kulisse, nicht darin (Notiz 0090).

use city_content::Registry;
use city_core::geom::world_to_mm;
use city_core::{AgentId, PlaceId, SimTime, Vec3};
use city_graybox::{PlanRect, nav_geometry};
use city_nav::motion::standpoint;
use city_nav_grid::GridBackend;
use city_scene::{SceneLayout, VisualState, scene, scene_time};
use city_sim::SimWorld;
use city_sim::scheduler::AgentIndex;
use std::path::Path;
use std::sync::Arc;

const DISTRICT: &str = "mini";

/// Was im Weg steht: Ort, Name, Grundfläche und ob es Kulisse ist.
type Solid = (PlaceId, String, PlanRect, bool);

struct Mini {
    registry: Registry,
    layout: SceneLayout,
    solid: Vec<Solid>,
    /// Radius eines Bewohners im Netz von LOD 0 (mm): So nah kommt auch dort niemand heran.
    radius: i32,
    sim: SimWorld,
}

fn setup() -> Mini {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let registry = Registry::load_dir(dir).expect("Content");
    let (gb, furn) = city_graybox::furnish_registry(&registry, DISTRICT).unwrap();
    let def = registry.district(DISTRICT).unwrap();
    let district = registry.district_layout(DISTRICT).unwrap();
    let geometry = nav_geometry(def, district, &gb, &furn);
    let layout = SceneLayout::from_registry(&registry, DISTRICT)
        .unwrap()
        .with_nav(&geometry, &furn);
    let furniture = furn.placements.iter();
    let furniture =
        furniture.filter_map(|p| Some((p.place, p.object.clone(), p.footprint?, false)));
    let decor = furn.decor.iter().filter(|d| d.blocks);
    let solid = furniture
        .chain(decor.map(|d| (d.place, d.key.clone(), d.way, true)))
        .collect();
    let radius = (geometry.agent.radius * 1_000.0).round() as i32;
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, DISTRICT).unwrap();
    sim.set_nav(Arc::new(GridBackend), geometry).unwrap();
    Mini {
        registry,
        layout,
        solid,
        radius,
        sim,
    }
}

impl Mini {
    /// Was an `place` näher als der Radius an `at` steht, mit dem Abstand (mm).
    fn too_near(&self, place: PlaceId, at: Vec3) -> impl Iterator<Item = (&Solid, f64)> {
        let [x, _, z] = world_to_mm(at);
        let here = self.solid.iter().filter(move |s| s.0 == place);
        here.filter_map(move |s| {
            let way = s.2;
            let dx = (way.x0 - x).max(x - way.x1).max(0);
            let dz = (way.y0 - z).max(z - way.y1).max(0);
            // Wie im Netz ein Quadrat um den Fußpunkt.
            (dx < self.radius && dz < self.radius).then(|| (s, f64::from(dx).hypot(f64::from(dz))))
        })
    }
}

/// Jeder Bewohner an jedem Ort: Der Standpunkt hängt nur an beiden. Gegenprobe: Der Standpunkt
/// der Simulation, an dem die Ansicht früher zeichnete, liegt oft zu nah an etwas.
#[test]
fn kein_standpunkt_liegt_in_kulisse() {
    let m = setup();
    let agents: Vec<AgentId> = (m.sim.world().resource::<AgentIndex>().0.keys().copied()).collect();
    // Möbel und Kulisse, je zu nah und mitten darin.
    let (mut pairs, mut before, mut far) = (0, [[0; 2]; 2], 0.0_f32);
    for here in m.layout.places() {
        for &agent in &agents {
            pairs += 1;
            let home = standpoint(agent, here.area());
            let near: Vec<_> = m.too_near(here.place, home).collect();
            for decor in [false, true] {
                let near = near.iter().filter(|(s, _)| s.3 == decor);
                let inside = near.clone().filter(|(_, d)| *d == 0.0).count();
                let row = &mut before[usize::from(decor)];
                row[0] += usize::from(near.count() > 0);
                row[1] += usize::from(inside > 0);
            }
            let shown = m.layout.standpoint(agent, here.place).unwrap();
            far = far.max((home.x - shown.x).hypot(home.z - shown.z));
            if near.is_empty() {
                assert_eq!(shown, home, "{agent} in {}: nichts im Weg", here.key);
            }
            let found: Vec<_> = m.too_near(here.place, shown).collect();
            assert!(found.is_empty(), "{agent} in {}: {found:?}", here.key);
            assert!(
                here.rect.contains_plan(shown, 0.0),
                "{agent} in {}",
                here.key
            );
        }
    }
    let [furniture, decor] = before;
    println!("{pairs} Paare aus Person und Ort, höchstens {far:.2} m versetzt");
    println!("früher zu nah und mitten darin: Möbel {furniture:?}, Kulisse {decor:?}");
    assert!(furniture[0] > 50 && decor[0] > 50);
    assert!(far < 2.0, "{far}");
}

/// Stichprobe über einen Dienstag: Die Szene zeigt Untätige auch dort.
#[test]
fn untaetige_stehen_daneben() {
    let mut m = setup();
    let mut standing = 0;
    for minute in 0..24 * 60 {
        m.sim.run_until(
            SimTime::at(1, 0, 0) + minute * SimTime::TICKS_PER_MINUTE,
            true,
        );
        let t = scene_time(m.sim.now(), 0.5);
        let shown = scene(&m.sim, &m.registry, DISTRICT, &m.layout, t);
        assert_eq!(shown.counters.full, 0, "alle in LOD 2");
        for v in &shown.agents {
            let goes = matches!(v.state, VisualState::Travelling { .. });
            if goes || m.sim.resting_body(v.agent).is_some() {
                continue;
            }
            standing += 1;
            let found: Vec<_> = m.too_near(v.place, v.position).collect();
            assert!(
                found.is_empty(),
                "{} um {}: {found:?}",
                v.label,
                shown.clock
            );
        }
    }
    assert!(standing > 1_000, "{standing}");
}
