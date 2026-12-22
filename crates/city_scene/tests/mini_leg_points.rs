//! Punkt eines Reisenden, an dem sein Körper beim Wechsel in LOD 0 beginnt,
//! gegen die Linie, die die Ansicht in LOD 2 zeigt (Issue #120): alle Kanten
//! von `mini` in beide Richtungen, alle Bewohner, 21 Anteile je Kante.

use city_content::Registry;
use city_core::geom::{mm_to_world, world_to_mm};
use city_core::{AgentId, Vec3};
use city_nav::geometry::{
    NavGeometry, NavPlace, NavPortal, leg_point_mm, project_leg_point, standpoint_mm,
};
use city_nav::motion::point_on_leg;
use city_nav::{EdgeKind, NavBackend, NavMeshData, TileId};
use city_nav_grid::GridBackend;
use city_scene::SceneLayout;
use city_sim::SimWorld;
use city_sim::scheduler::AgentIndex;
use std::collections::BTreeMap;
use std::path::Path;

const DISTRICT: &str = "mini";
const PARTS: u64 = 20;

/// Eine Probe: Kante, Punkt der Simulation und Punkt der Ansicht.
struct Probe<'a> {
    agent: AgentId,
    from: &'a NavPlace,
    to: &'a NavPlace,
    portal: &'a NavPortal,
    at: ([i32; 3], bool),
    shown: Vec3,
    /// Stück der Linie, auf dem die Ansicht ihn zeigt.
    segment: u8,
}

struct Mini {
    geo: NavGeometry,
    scene: SceneLayout,
    agents: Vec<AgentId>,
}

fn setup() -> Mini {
    let registry = Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content muss laden und die Validierung bestehen");
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, DISTRICT).unwrap();
    Mini {
        geo: city_graybox::registry_nav_geometry(&registry, DISTRICT).unwrap(),
        scene: SceneLayout::from_registry(&registry, DISTRICT).unwrap(),
        agents: sim
            .world()
            .resource::<AgentIndex>()
            .0
            .keys()
            .copied()
            .collect(),
    }
}

impl Mini {
    /// Ruft `f` für jede Probe auf; liefert die Zahl der Kanten.
    fn each(&self, mut f: impl FnMut(Probe<'_>)) -> usize {
        let mut edges = 0;
        for (&(from, to), edge) in self.scene.edges() {
            let Some(portal) = self
                .geo
                .portal_between(from, to)
                .filter(|p| !p.points.is_empty())
            else {
                continue;
            };
            edges += 1;
            let (a, b) = (self.geo.place(from).unwrap(), self.geo.place(to).unwrap());
            for &agent in &self.agents {
                let line = self.scene.leg(agent, from, to).unwrap();
                for part in 0..=PARTS {
                    let cost = edge.cost_ticks;
                    let elapsed = cost * part / PARTS;
                    let shown = point_on_leg(&line, elapsed as f32 / cost as f32);
                    f(Probe {
                        agent,
                        from: a,
                        to: b,
                        portal,
                        at: leg_point_mm(agent, a, b, portal, elapsed, cost),
                        shown: shown.position,
                        segment: shown.segment,
                    });
                }
            }
        }
        edges
    }
}

/// Waagerechter und räumlicher Abstand in Metern.
fn distances(a: Vec3, b: Vec3) -> [f64; 2] {
    let [x, y, z] = [a.x - b.x, a.y - b.y, a.z - b.z].map(f64::from);
    [(x * x + z * z).sqrt(), (x * x + y * y + z * z).sqrt()]
}

/// Die Fassung in mm ist die Linie der Ansicht, auf 2 mm genau und auf
/// derselben Seite des Portals (außer genau am Portal).
#[test]
fn leg_point_gleich_ansicht() {
    let mini = setup();
    let mut worst = 0;
    let edges = mini.each(|p| {
        let (got, beyond) = p.at;
        let want = world_to_mm(p.shown);
        let off = (0..3).map(|k| got[k].abs_diff(want[k])).max().unwrap();
        worst = worst.max(off);
        let name = format!("{:?}: {} → {}", p.agent, p.from.place, p.to.place);
        assert!(off <= 2, "{name}: {got:?} statt {want:?}");
        let [x, z] = p.portal.plan_mm.unwrap();
        if got[0].abs_diff(x).max(got[2].abs_diff(z)) > 2 {
            assert_eq!(beyond, p.segment == 1, "{name}: Seite bei {got:?}");
        }
    });
    println!("{edges} Kanten, größte Abweichung je Achse {worst} mm");
    assert_eq!((edges, mini.agents.len()), (160, 30));
}

#[derive(Default)]
struct Spread {
    probes: usize,
    under_1m: usize,
    under_1m_3d: usize,
    max: [f64; 2],
    /// Probe mit dem größten waagerechten Abstand.
    worst: String,
}

/// Abstand zwischen der Linie der Ansicht und dem Punkt auf dem Netz, an dem
/// der Körper beginnt. Vorläufige Grenze (Frage an Peter): waagerecht in
/// mindestens 99 % der Fälle unter 1 m, nie über 1,5 m.
#[test]
fn kantenpunkt_aufs_netz() {
    let mini = setup();
    let meshes: BTreeMap<TileId, NavMeshData> = mini
        .geo
        .tiles
        .iter()
        .map(|t| {
            let mesh = GridBackend.build(&t.input, &mini.geo.settings).unwrap();
            (t.tile, mesh)
        })
        .collect();
    let nearest = |tile: TileId, p: [i32; 3]| {
        GridBackend
            .nearest_walkable(&meshes[&tile], mm_to_world(p))
            .map(world_to_mm)
    };
    let mut kinds: BTreeMap<&str, Spread> = BTreeMap::new();
    let mut without_mesh = 0;
    mini.each(|p| {
        let (point, _) =
            project_leg_point(p.from, p.to, p.portal, p.at, nearest).unwrap_or_else(|| {
                without_mesh += 1;
                let side = if p.at.1 { p.to } else { p.from };
                (standpoint_mm(p.agent, side), side.tile)
            });
        let off = distances(mm_to_world(point), p.shown);
        let kind = match p.portal.kind {
            EdgeKind::Door => "Tür",
            EdgeKind::Passage => "Durchgang",
            EdgeKind::Sidewalk => "Gehweg",
            EdgeKind::Stairs => "Treppe",
            EdgeKind::Tram => unreachable!("Tram hat keine Übergabepunkte"),
        };
        for name in [kind, "alle"] {
            let s = kinds.entry(name).or_default();
            s.probes += 1;
            s.under_1m += usize::from(off[0] < 1.0);
            s.under_1m_3d += usize::from(off[1] < 1.0);
            if off[0] > s.max[0] {
                let place = |q: &NavPlace| &mini.scene.place(q.place).unwrap().key;
                s.worst = format!("{} → {}, {:?}", place(p.from), place(p.to), p.agent);
            }
            s.max = [s.max[0].max(off[0]), s.max[1].max(off[1])];
        }
    });
    for (kind, s) in &kinds {
        let share = |n: usize| 100.0 * n as f64 / s.probes as f64;
        println!(
            "{kind:9} {:6} Proben, unter 1 m waagerecht {:.3} %, räumlich {:.3} %, \
             größter Abstand {:.3} m, räumlich {:.3} m ({})",
            s.probes,
            share(s.under_1m),
            share(s.under_1m_3d),
            s.max[0],
            s.max[1],
            s.worst
        );
    }
    assert_eq!(without_mesh, 0, "ohne begehbaren Punkt");
    for (kind, s) in &kinds {
        assert!(
            s.under_1m * 100 >= s.probes * 99,
            "{kind}: {} von {} unter 1 m",
            s.under_1m,
            s.probes
        );
        assert!(s.max[0] <= 1.5, "{kind}: {} m, {}", s.max[0], s.worst);
    }
}
