//! Feld zu einem Bewohner am Mini-Viertel (Issue #124): Peter Schwarz, der
//! Bäcker, am Dienstagmorgen.

use city_content::Registry;
use city_core::{AgentId, SimTime};
use city_scene::{SceneLayout, agent_lines};
use city_sim::scheduler::AgentIndex;
use city_sim::{CurrentTask, Identity, SimWorld, TaskPhase};
use std::path::Path;

const DISTRICT: &str = "mini";

struct Mini {
    registry: Registry,
    layout: SceneLayout,
    sim: SimWorld,
    baker: AgentId,
}

/// Die Welt Dienstag um `hour:minute`.
fn setup(hour: u64, minute: u64) -> Mini {
    let registry = Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content muss laden und die Validierung bestehen");
    let layout = SceneLayout::from_registry(&registry, DISTRICT).unwrap();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, DISTRICT).unwrap();
    sim.run_until(SimTime::at(1, hour, minute), true);
    let baker = *agents(&sim)
        .iter()
        .find(|&&id| {
            let entity = sim.world().resource::<AgentIndex>().0[&id];
            let identity = sim.world().get::<Identity>(entity);
            identity.is_some_and(|i| i.full_name() == "Peter Schwarz")
        })
        .unwrap();
    Mini {
        registry,
        layout,
        sim,
        baker,
    }
}

fn agents(sim: &SimWorld) -> Vec<AgentId> {
    let index = &sim.world().resource::<AgentIndex>().0;
    index.keys().copied().collect()
}

impl Mini {
    fn phase(&self) -> Option<&TaskPhase> {
        let world = self.sim.world();
        let entity = world.resource::<AgentIndex>().0[&self.baker];
        world.get::<CurrentTask>(entity).map(|t| &t.phase)
    }

    /// Schritt für Schritt bis zu einem Zustand des Bäckers.
    fn step_until(&mut self, found: impl Fn(Option<&TaskPhase>) -> bool) {
        let end = SimTime::at(1, 12, 0);
        while !found(self.phase()) {
            assert!(self.sim.now() < end, "kommt nicht vor");
            self.sim.step();
        }
    }

    fn lines(&self, id: AgentId) -> Vec<String> {
        agent_lines(&self.sim, &self.registry, &self.layout, id).unwrap()
    }
}

/// Ein-Schritt-Task, Weg über mehrere Orte, Warten auf andere, ohne Task. Das
/// Ziel ist der Ort des Schritts, nicht der nächste auf dem Weg.
#[test]
fn agent_lines_follow_the_phase() {
    let mut m = setup(4, 0);
    let who = "Peter Schwarz · Bäcker · LOD 2";
    let baker = m.baker;
    // Ein-Schritt-Tasks tragen die ID ihrer Interaktion.
    assert_eq!(m.lines(baker), [who, "Duschen (shower.use) · bis 04:05:53"]);
    // Ein Task mit mehreren Schritten nennt auch den laufenden.
    m.sim.run_until(SimTime::at(1, 4, 10), true);
    let cooking = "Kochen (food.cook) · Kochen und essen bis 04:24:25";
    assert_eq!(m.lines(baker), [who, cooking]);

    m.sim.run_until(SimTime::at(1, 4, 40), true);
    assert_eq!(m.lines(baker), [who, "—"]);

    m.sim.run_until(SimTime::at(1, 4, 52), true);
    assert_eq!(
        m.lines(baker),
        [
            who,
            "Backen (oven.bake) · unterwegs bis 04:57:14",
            "nächster Ort Treppenhaus 1. OG · Ziel Backstube EG"
        ]
    );
    // Draußen gibt es kein Stockwerk.
    m.sim.run_until(SimTime::at(1, 4, 55), true);
    assert_eq!(m.lines(baker)[2], "nächster Ort Gehweg · Ziel Backstube EG");

    // Der Bäcker wartet an der Kasse auf Kundschaft.
    m.step_until(|p| matches!(p, Some(TaskPhase::AwaitingPartners { .. })));
    let lines = m.lines(baker);
    assert_eq!(lines.len(), 2);
    let start = "Bezahlen an der Kasse (checkout.pay) · wartet, höchstens bis ";
    assert!(lines[1].starts_with(start), "{}", lines[1]);
}

/// Wer in der Außenwelt ist, hat auch ein Feld; wen es nicht gibt, keins.
#[test]
fn agent_lines_outside_and_unknown() {
    let m = setup(8, 0);
    let all = agents(&m.sim);
    let fields = all.iter().map(|&id| m.lines(id));
    let away = fields
        .filter(|l| l[1].contains("Schicht in der Außenwelt"))
        .count();
    assert!(away >= 3, "{away}");
    let nobody = AgentId(all.iter().map(|id| id.0).max().unwrap() + 1);
    assert_eq!(agent_lines(&m.sim, &m.registry, &m.layout, nobody), None);
}
