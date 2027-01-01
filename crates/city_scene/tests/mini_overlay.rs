//! Feld und Weg zu einem Bewohner am Mini-Viertel (Issue #124): Peter Schwarz,
//! der Bäcker, am Dienstagmorgen.

use city_content::Registry;
use city_core::{AgentId, SimTime, Vec3};
use city_graybox::nav_geometry;
use city_nav::EdgeKind;
use city_nav::motion::floor_y;
use city_nav_grid::GridBackend;
use city_scene::{
    AgentVisual, PathAhead, SceneLayout, VisualState, agent_field, agent_lines, agent_visuals,
    path_ahead, scene_time, stuck_text,
};
use city_sim::body::mm_to_world;
use city_sim::scheduler::AgentIndex;
use city_sim::{CurrentTask, Identity, NavStats, SimWorld, Stuck, StuckKind, TaskPhase};
use std::path::Path;
use std::sync::Arc;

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

    /// Gibt der Simulation die Navigation, wie im Spiel.
    fn with_nav(mut self) -> Self {
        let (gb, furn) = city_graybox::furnish_registry(&self.registry, DISTRICT).unwrap();
        let geometry = nav_geometry(
            self.registry.district(DISTRICT).unwrap(),
            self.registry.district_layout(DISTRICT).unwrap(),
            &gb,
            &furn,
        );
        self.layout = self.layout.with_nav(&geometry, &furn);
        self.sim.set_nav(Arc::new(GridBackend), geometry).unwrap();
        self
    }

    /// Kapsel und Weg zum Bruchteil `frac` des Ticks; `None`, wenn unsichtbar.
    fn path(&self, id: AgentId, frac: f64) -> Option<(AgentVisual, PathAhead)> {
        let t = scene_time(self.sim.now(), frac);
        let v = agent_visuals(&self.sim, &self.registry, DISTRICT, &self.layout, t)
            .into_iter()
            .find(|v| v.agent == id)?;
        let path = path_ahead(&self.sim, &self.layout, &v, t);
        Some((v, path))
    }

    /// Liegt `p` im Ort `name`?
    fn inside(&self, name: &str, p: Vec3) -> bool {
        let place = self.layout.places().find(|p| p.name == name).unwrap();
        let r = &place.rect;
        (r.min_x..=r.max_x).contains(&p.x) && (r.min_z..=r.max_z).contains(&p.z)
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
    assert_eq!(m.lines(baker), [who, "Duschen (shower.use) · bis 04:02:51"]);
    m.sim.run_until(SimTime::at(1, 4, 40), true);
    assert_eq!(m.lines(baker), [who, "—"]);
    // Im Spiel steht dasselbe ohne LOD und IDs.
    let plain = |m: &Mini| agent_field(&m.sim, &m.registry, &m.layout, baker, false).unwrap();
    assert_eq!(plain(&m), ["Peter Schwarz · Bäcker"]);

    m.sim.run_until(SimTime::at(1, 4, 52), true);
    assert_eq!(
        m.lines(baker),
        [
            who,
            "Backen (oven.bake) · unterwegs bis 04:57:14",
            "nächster Ort Treppenhaus 1. OG · Ziel Backstube EG"
        ]
    );
    assert_eq!(plain(&m)[1], "Backen · unterwegs bis 04:57:14");
    // Draußen gibt es kein Stockwerk.
    m.sim.run_until(SimTime::at(1, 4, 55), true);
    assert_eq!(m.lines(baker)[2], "nächster Ort Gehweg · Ziel Backstube EG");

    // Ein Task mit mehreren Schritten nennt auch den laufenden. Der
    // Handwerker derselben Wohnung kocht.
    m.sim.run_until(SimTime::at(1, 6, 20), true);
    let cook = agents(&m.sim)
        .into_iter()
        .map(|id| m.lines(id))
        .find(|l| l[0].contains("Handwerker"))
        .unwrap();
    let cooking = "Kochen (food.cook) · Kochen und essen bis 06:38:02";
    assert_eq!(cook[1..], [cooking]);

    // Der andere Bäcker wartet an der Kasse auf Kundschaft.
    m.baker = agents(&m.sim)
        .into_iter()
        .find(|&id| m.lines(id)[0].starts_with("Tobias Becker"))
        .unwrap();
    m.step_until(|p| matches!(p, Some(TaskPhase::AwaitingPartners { .. })));
    let lines = m.lines(m.baker);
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

/// Zahl und letzter Festhänger, mit Ort und Zeit wie im übrigen Overlay. Ohne
/// Festhänger steht nichts da.
#[test]
fn stuck_text_names_the_last_one() {
    let m = setup(0, 0);
    let text = |stats: &NavStats| stuck_text(stats, &m.sim, &m.layout);
    let walks = NavStats {
        edges: 900,
        inner: 30,
        cut_short: 4,
        ..NavStats::default()
    };
    assert_eq!(text(&walks), None);
    let place = m.layout.places().find(|p| p.name == "Bäckerei").unwrap();
    let mut stuck = NavStats {
        fallbacks: 1,
        late: 1,
        last_stuck: Some(Stuck {
            at: SimTime::at(0, 7, 12),
            agent: m.baker,
            place: place.place,
            kind: StuckKind::Late,
        }),
        ..walks
    };
    assert_eq!(
        text(&stuck).unwrap(),
        "Festhänger 2 · zuletzt Peter Schwarz in Bäckerei EG, Mo 07:12"
    );
    // Wer nicht mehr da ist, steht mit seiner Nummer da.
    stuck.last_stuck.as_mut().unwrap().agent = AgentId(7);
    assert!(text(&stuck).unwrap().contains("zuletzt agent#7 in"));
}

fn dist(a: Vec3, b: Vec3) -> f32 {
    ((b.x - a.x).powi(2) + (b.y - a.y).powi(2) + (b.z - a.z).powi(2)).sqrt()
}

fn length(line: &[Vec3]) -> f32 {
    line.windows(2).map(|w| dist(w[0], w[1])).sum()
}

/// LOD 0, von der Haustür bis zur Backstube: Die Linie beginnt am Körper, endet
/// am Ende seines Wegs und ist so lang wie der Rest davon; die Kanten danach
/// führen bis ans Ziel. Wer nicht geht, hat keine. Das Feld nennt LOD 0.
#[test]
fn path_starts_at_the_body() {
    let mut m = setup(4, 40).with_nav();
    let baker = m.baker;
    assert_eq!(m.path(baker, 0.5).unwrap().1, PathAhead::default());
    m.sim.set_full_for_test(baker).unwrap();
    assert_eq!(m.lines(baker)[0], "Peter Schwarz · Bäcker · LOD 0");
    let (mut walking, mut middle, mut ahead) = (0, 0, 0);
    while m.sim.now() < SimTime::at(1, 5, 0) {
        let (v, path) = m.path(baker, 0.5).unwrap();
        let Some(leg) = &m.sim.body(baker).unwrap().leg else {
            assert!(path.walked.is_empty());
            m.sim.step();
            continue;
        };
        walking += 1;
        assert_eq!(path.walked[0], v.position);
        let end = mm_to_world(*leg.points_mm.last().unwrap());
        assert!(dist(*path.walked.last().unwrap(), end) < 1e-4);
        let done = (scene_time(m.sim.now(), 0.5) - leg.depart.ticks() as f64)
            / (leg.arrive - leg.depart) as f64;
        let rest = (1.0 - done.clamp(0.0, 1.0)) * leg.total_mm() as f64 / 1_000.0;
        assert!((f64::from(length(&path.walked)) - rest).abs() < 0.02);
        middle += u32::from(path.walked.len() < leg.points_mm.len());
        if let Some(TaskPhase::Travelling { remaining, .. }) = m.phase()
            && !remaining.is_empty()
        {
            assert_eq!(path.planned.first(), path.walked.last());
            assert!(m.inside("Backstube", *path.planned.last().unwrap()));
            ahead += 1;
        }
        m.sim.step();
    }
    // Der Weg hat Ecken, und hinter manchen ist er schon.
    assert!(walking > 500 && middle > 100, "{walking}, {middle}");
    assert!(ahead > 400, "{ahead}");
}

/// LOD 2, sieben Kanten bis zur Backstube: Die laufende Kante beginnt an der
/// Kapsel, die geplanten schließen an und enden im Zielort. Treppen steigen
/// gleichmäßig.
#[test]
fn path_reaches_the_target() {
    let mut m = setup(4, 49).with_nav();
    let baker = m.baker;
    m.step_until(|p| matches!(p, Some(TaskPhase::Travelling { .. })));
    let mut legs = Vec::new();
    while let Some(TaskPhase::Travelling { remaining, .. }) = m.phase().cloned() {
        let (v, path) = m.path(baker, 0.5).unwrap();
        assert_eq!(path.walked[0], v.position);
        let end = path.planned.last().or(path.walked.last()).unwrap();
        assert!(m.inside("Backstube", *end));
        assert_eq!(path.planned.is_empty(), remaining.is_empty());
        if let Some(first) = path.planned.first() {
            assert_eq!(first, path.walked.last().unwrap());
        }
        legs.push(remaining.len());
        m.sim.step();
    }
    legs.dedup();
    assert_eq!(legs, [6, 5, 4, 3, 2, 1, 0]);
    assert_eq!(m.path(baker, 0.5).unwrap().1, PathAhead::default());
}

/// Auf der Treppe steigt die Linie vor und hinter dem Knick gleich steil, wie die
/// Kapsel geht, auch auf den Treppen, die noch kommen.
#[test]
fn path_follows_the_stairs() {
    let mut m = setup(4, 49);
    let baker = m.baker;
    let slope = |a: Vec3, b: Vec3| {
        let way = ((b.x - a.x).powi(2) + (b.z - a.z).powi(2)).sqrt();
        (b.y - a.y) / way
    };
    let (mut now, mut later) = (0, 0);
    while m.sim.now() < SimTime::at(1, 4, 54) {
        let (v, path) = m.path(baker, 0.5).unwrap();
        let stairs = matches!(
            v.state,
            VisualState::Travelling {
                kind: EdgeKind::Stairs,
                ..
            }
        );
        if let ([a, b, c], true) = (path.walked.as_slice(), stairs) {
            assert!((slope(*a, *b) - slope(*b, *c)).abs() < 1e-3, "{path:?}");
            now += 1;
        }
        for w in path.planned.windows(3).filter(|w| w[0].y != w[2].y) {
            // In der Mitte ein Knick und kein Standpunkt auf einem Stockwerk.
            if w[1].y % floor_y(1) != 0.0 {
                assert!((slope(w[0], w[1]) - slope(w[1], w[2])).abs() < 1e-3);
                later += 1;
            }
        }
        m.sim.step();
    }
    assert!(now > 100 && later > 100, "{now} {later}");
}

/// Wer mit der Tram fährt, dessen Linie endet an der Haltestelle.
#[test]
fn path_ends_before_the_tram() {
    let mut m = setup(7, 0);
    let stop = m
        .layout
        .places()
        .find(|p| p.name == "Haltestelle")
        .unwrap()
        .place;
    let mut seen = 0;
    while m.sim.now() < SimTime::at(1, 7, 40) {
        for id in agents(&m.sim) {
            let lines = m.lines(id);
            if lines.len() < 3 || !lines[2].ends_with("Arbeitsplätze außerhalb") {
                continue;
            }
            // In der Tram ist er unsichtbar und hat keine Linie.
            let Some((_, path)) = m.path(id, 0.0) else {
                continue;
            };
            let end = path.planned.last().or(path.walked.last());
            assert_eq!(end, m.layout.standpoint(id, stop).as_ref());
            seen += 1;
        }
        m.sim.run_until(m.sim.now() + 60, true);
    }
    assert!(seen > 20, "{seen}");
}
