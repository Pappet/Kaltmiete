//! Begehung von `mini` ohne Fenster: alle Treppen, alle Türen, ein Rundgang
//! durch alle Orte, das Gelände und ein Irrlauf mit zufälligen Richtungen.
//!
//! Die Kollider sind dieselben wie im Spiel (`colliders::spawn_all`), die
//! Wegpunkte kommen aus der Graubox und der Navigation. Hängt die Kapsel, nennt
//! der Test Ort und Messwert.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use bevy::ecs::system::SystemState;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use city_content::{OutdoorZoneKind, Registry};
use city_core::hash::splitmix64;
use city_core::{PlaceId, TimeScale};
use city_graybox::colliders::stair_ramps;
use city_graybox::coords::{floor_elevation_mm, mm_to_meters};
use city_graybox::{
    Furnishing, Graybox, NavInput, NavPoint, PlanRect, Space, WallAxis, nav_point_world,
};
use city_nav::{AgentShape, EdgeKind, NavBackend, NavMeshData, NavSettings, TileId};
use city_nav_grid::GridBackend;
use city_physics::prelude::walk::{
    WalkConfig, WalkInput, WalkReport, WalkState, player_shape, walk_step, wish_from_yaw,
};
use city_physics::prelude::*;

use crate::locks::LockFace;
use crate::{args, colliders, graybox, player};

mod stairs;

const HZ: f32 = 64.0;
const MM: f32 = 0.001;
/// So viele Schritte ohne Fortschritt gelten als Hängen: 0,5 s.
const STALL_STEPS: u32 = 32;
/// Fortschritt, der den Zähler zurücksetzt (Meter).
const PROGRESS: f32 = 0.01;
/// Ab diesem Abstand gilt ein Wegpunkt als erreicht (Meter, Grundriss), siehe
/// [`Mini::reached`].
const REACHED: f32 = 0.1;

pub fn registry() -> Registry {
    Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content lädt")
}

/// Plugins für statische Kollider ohne Fenster; feste 64 Schritte je Sekunde.
pub fn physics_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        TransformPlugin,
        bevy::asset::AssetPlugin::default(),
        bevy::mesh::MeshPlugin,
        CityPhysicsPlugin,
    ))
    .insert_resource(TimeUpdateStrategy::ManualDuration(step_time()));
    app
}

/// Alle Kollider des Viertels, mit derselben Funktion wie das Spiel.
pub fn spawn_mini(app: &mut App, gb: &Graybox, furn: &Furnishing) {
    let mut commands = app.world_mut().commands();
    colliders::spawn_all(&mut commands, gb, furn);
    app.world_mut().flush();
}

fn step_time() -> Duration {
    Duration::from_secs_f32(1.0 / HZ)
}

/// Das begehbare Viertel und der Zugriff für [`walk_step`].
struct Mini {
    gb: Graybox,
    spaces: Vec<Space>,
    nav: NavInput,
    streets: Vec<PlanRect>,
    app: App,
    query: SystemState<MoveAndSlide<'static, 'static>>,
    shape: Collider,
    cfg: WalkConfig,
    /// Abstand, ab dem ein Wegpunkt als erreicht gilt.
    reached: f32,
}

/// Verlauf eines Wegs.
#[derive(Clone, Copy, Debug, Default)]
struct Trace {
    steps: u32,
    /// Schritte ohne Boden.
    airborne: u32,
    /// Größte Tiefe unter dem letzten Boden dabei (Meter).
    drop: f32,
    /// Längste Zeit ohne Fortschritt (Schritte) und ihr Ort.
    stall: u32,
    stall_at: Vec3,
}

impl Mini {
    fn new() -> Self {
        Self::with(WalkConfig::default())
    }

    fn with(cfg: WalkConfig) -> Self {
        Self::build(cfg, true)
    }

    /// `faces`: mit den Flächen für gesperrte Türen, wie im Spiel.
    fn build(cfg: WalkConfig, faces: bool) -> Self {
        let reg = registry();
        let def = reg.district("mini").unwrap();
        let layout = reg.district_layout("mini").unwrap();
        let (gb, furn) = city_graybox::furnish_registry(&reg, "mini").unwrap();
        let (spaces, _) = city_graybox::spaces(def, layout);
        let nav = city_graybox::nav_input(def, layout, &gb, &furn);
        let streets = def
            .outdoor
            .iter()
            .filter(|z| z.kind == OutdoorZoneKind::Street)
            .map(|z| PlanRect::from_grid(&z.rect))
            .collect();
        let mut app = physics_app();
        app.finish();
        app.cleanup();
        if faces {
            spawn_mini(&mut app, &gb, &furn);
        } else {
            // Nicht erst erzeugen und löschen: Beim Löschen trägt Avian einen
            // abgeschalteten Kollider kurz in den Suchbaum ein.
            colliders::spawn_solid(&mut app.world_mut().commands(), &gb, &furn);
            app.world_mut().flush();
        }
        let mut ray = SystemState::<SpatialQuery>::new(app.world_mut());
        let door = gb.openings[0].center();
        let probe = Vec3::new(door.x, door.y + 1.0, door.z);
        let ready = (1..=5).any(|_| {
            app.update();
            let query = ray.get(app.world()).unwrap();
            let filter = SpatialQueryFilter::default();
            query
                .cast_ray(probe, Dir3::NEG_Y, 2.0, true, &filter)
                .is_some()
        });
        assert!(ready, "Kollider-Baum nach 5 Frames leer");
        let query = SystemState::new(app.world_mut());
        Self {
            gb,
            spaces,
            nav,
            streets,
            app,
            query,
            shape: player_shape(),
            cfg,
            reached: REACHED,
        }
    }

    /// Tempo gehend oder rennend (m/s).
    fn speed(&self, run: bool) -> f32 {
        if run {
            self.cfg.run_speed
        } else {
            self.cfg.speed
        }
    }

    fn step(&mut self, state: &mut WalkState, wish: Vec3, run: bool) -> WalkReport {
        let mas = self.query.get(self.app.world()).unwrap();
        let input = WalkInput { wish, run };
        walk_step(&mas, &self.shape, state, input, step_time(), &self.cfg)
    }

    /// Stellt den Spieler auf den Boden bei `foot`. Fehler, wenn dort kein
    /// Platz ist: Dann schiebt ihn Avian zur Seite oder er steht zu hoch.
    fn stand(&mut self, foot: Vec3) -> Result<WalkState, String> {
        let mut state = WalkState::at(foot + Vec3::Y * 0.06);
        for _ in 0..64 {
            if self.step(&mut state, Vec3::ZERO, false).grounded {
                let off = state.foot - foot;
                return if off.with_y(0.0).length() < 5.0 * MM && off.y.abs() < 15.0 * MM {
                    Ok(state)
                } else {
                    Err(format!("Start {foot} blockiert, steht bei {}", state.foot))
                };
            }
        }
        Err(format!("kein Boden unter {foot}: {state:?}"))
    }

    /// Geht die Wegpunkte im Grundriss ab. Fehler mit Ort, wenn es
    /// [`STALL_STEPS`] lang nicht vorangeht. `each` sieht jeden Schritt.
    fn follow(
        &mut self,
        state: &mut WalkState,
        path: &[Vec3],
        run: bool,
        mut each: impl FnMut(Vec3, Vec3),
    ) -> Result<Trace, String> {
        let mut trace = Trace::default();
        for (i, &target) in path.iter().enumerate() {
            let (mut best, mut since) = (f32::MAX, 0);
            loop {
                let way = (target - state.foot).with_y(0.0);
                if way.length() < self.reached {
                    break;
                }
                if way.length() < best - PROGRESS {
                    (best, since) = (way.length(), 0);
                }
                let from = state.foot;
                let report = self.step(state, way.normalize(), run);
                each(from, state.foot);
                trace.steps += 1;
                if !report.grounded {
                    trace.airborne += 1;
                    trace.drop = trace.drop.max(state.last_safe.y - state.foot.y);
                }
                since += 1;
                if since > trace.stall {
                    (trace.stall, trace.stall_at) = (since, state.foot);
                }
                if since > STALL_STEPS || report.reset {
                    return Err(format!(
                        "hängt bei {} auf dem Weg zu Punkt {i} {target}, noch {:.3} m, \
                         {} Flächen, {state:?}",
                        state.foot,
                        way.length(),
                        report.hits
                    ));
                }
            }
        }
        Ok(trace)
    }
}

/// Sim-Vektor als Bevy-Vektor.
fn vec3(p: city_nav::Vec3) -> Vec3 {
    Vec3::new(p.x, p.y, p.z)
}

/// Länge eines Wegs in Metern.
fn length(path: &[Vec3]) -> f32 {
    path.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// Obergrenze der Dauer: Strecke bei vollem Tempo, Anlauf und
/// Richtungswechsel, dazu 15 %.
fn time_limit(path: &[Vec3], speed: f32) -> f32 {
    let turns = path.len().saturating_sub(2) as f32;
    1.15 * (length(path) / speed + 0.25 + 0.35 * turns)
}

fn world(p: [i32; 3]) -> Vec3 {
    Vec3::from(p.map(mm_to_meters))
}

/// Jede Treppe hoch und runter, gehend und rennend: nie in der Luft, volles
/// Tempo auf beiden Läufen, am Ende auf Bodenhöhe.
#[test]
fn mini_alle_treppen() {
    let problems = stairs(Mini::new());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Rumpf von [`mini_alle_treppen`]; gibt die Verstöße zurück.
fn stairs(mut mini: Mini) -> Vec<String> {
    let mut problems = Vec::new();
    let stairs = mini.gb.stairs.clone();
    assert_eq!(stairs.len(), 7);
    for st in &stairs {
        let [(f1, t1), (f2, t2)] = stair_ramps(st).map(|(a, b)| (world(a), world(b)));
        // Entlang der Läufe, vom Antritt zum Podest.
        let along = (t1 - f1).with_y(0.0).normalize();
        let landing = 0.6;
        let up = [
            f1 - along * 0.7,
            t1 + along * landing,
            f2 + along * (landing - 0.275),
            t2 - along * 0.9,
        ];
        let mut down = up;
        down.reverse();
        for (path, end_y) in [(up, t2.y), (down, f1.y)] {
            for run in [false, true] {
                let v = mini.speed(run);
                let label = format!(
                    "{} → {}, Ziel {end_y} m, {v} m/s",
                    st.lower_key, st.upper_key
                );
                let mut state = match mini.stand(path[0]) {
                    Ok(state) => state,
                    Err(e) => {
                        problems.push(format!("{label}: {e}"));
                        continue;
                    }
                };
                let (mut slowest, mut fastest) = (f32::MAX, 0.0_f32);
                // Auf einem Lauf, 0,3 m nach Fuß und vor Kopf (Grundriss).
                let on_flight = |p: Vec3| {
                    [(f1, t1), (f2, t2)].iter().any(|(a, b)| {
                        let dir = (b - a).with_y(0.0);
                        let rel = (p - a).with_y(0.0);
                        let u = rel.dot(dir.normalize());
                        let side = (rel - dir.normalize() * u).length();
                        // Unter Lauf 1 des nächsten Stockwerks liegt derselbe
                        // Grundriss, deshalb auch die Höhe prüfen.
                        let y = a.y + (b.y - a.y) * u / dir.length();
                        side < 0.5
                            && (0.3..=dir.length() - 0.3).contains(&u)
                            && (p.y - y).abs() < 0.1
                    })
                };
                let trace = mini.follow(&mut state, &path, run, |a, b| {
                    if on_flight(a) && on_flight(b) {
                        let v = a.distance(b) * HZ;
                        (slowest, fastest) = (slowest.min(v), fastest.max(v));
                    }
                });
                let trace = match trace {
                    Ok(trace) => trace,
                    Err(e) => {
                        problems.push(format!("{label}: {e}"));
                        continue;
                    }
                };
                let secs = trace.steps as f32 / HZ;
                let limit = time_limit(&path, v);
                eprintln!(
                    "{label}: {secs:.2} s (höchstens {limit:.2}), auf den Läufen \
                     {slowest:.3}..{fastest:.3} m/s, Fuß {:.4}",
                    state.foot.y
                );
                let off = (state.foot.y - end_y).abs();
                for (ok, what) in [
                    (
                        trace.airborne == 0,
                        format!("{} Schritte in der Luft", trace.airborne),
                    ),
                    (off <= 15.0 * MM, format!("endet {off:.3} m daneben")),
                    (
                        slowest >= v * 0.95 && fastest <= v * 1.05,
                        format!("{slowest:.3}..{fastest:.3} m/s auf den Läufen"),
                    ),
                    (secs <= limit, format!("{secs:.2} s statt {limit:.2} s")),
                ] {
                    if !ok {
                        problems.push(format!("{label}: {what}"));
                    }
                }
            }
        }
    }
    problems
}

/// Jede Treppe mit gehaltener Taste statt mit Wegpunkten: bis 60° neben der
/// Achse und bis 0,3 m neben der Mitte des Laufs, soweit die Kapsel dort
/// zwischen die Wände passt. Sie gleitet dabei an der Treppenwand entlang, und
/// am Kopf des Laufs streift der Fuß die Kante des Podests. Kein Halt, und
/// niemand fällt tiefer als eine Stufe.
#[test]
fn mini_treppen_schief() {
    let mut mini = Mini::new();
    let stairs = mini.gb.stairs.clone();
    let mut stuck = Vec::new();
    let (mut runs, mut falls, mut longest) = (0, 0, 0);
    for st in &stairs {
        for (lane, (a, b)) in stair_ramps(st).into_iter().enumerate() {
            let (a, b) = (world(a), world(b));
            // Alle Treppen in `mini` laufen entlang Z, quer liegt X.
            assert_eq!(st.axis, WallAxis::AlongZ);
            let (v0, v1) = st.lanes()[lane];
            let fits = mm_to_meters(v0) + 0.3 - MM..=mm_to_meters(v1) - 0.3 + MM;
            for (from, to) in [(a, b), (b, a)] {
                let ahead = (to - from).with_y(0.0).normalize();
                let side = Vec3::new(-ahead.z, 0.0, ahead.x);
                for offset in -6..=6 {
                    let offset = offset as f32 * 0.05;
                    let start = from + ahead * 0.1 + side * offset + Vec3::Y * 0.15;
                    if !fits.contains(&start.x) {
                        continue;
                    }
                    for degrees in [
                        -60.0_f32, -45.0, -30.0, -15.0, -10.0, -5.0, -2.0, 0.0, 2.0, 5.0, 10.0,
                        15.0, 30.0, 45.0, 60.0,
                    ] {
                        for run in [false, true] {
                            let wish = Quat::from_rotation_y(degrees.to_radians()) * ahead;
                            let mut state = WalkState::at(start);
                            for _ in 0..40 {
                                mini.step(&mut state, Vec3::ZERO, false);
                            }
                            runs += 1;
                            let origin = state.foot;
                            let (mut best, mut since) = (0.0, 0);
                            while best < 2.3 {
                                let safe = state.last_safe.y;
                                mini.step(&mut state, wish, run);
                                if safe - state.foot.y > stairs::MAX_DROP {
                                    falls += 1;
                                    break;
                                }
                                let way = (state.foot - origin).dot(ahead);
                                if way > best + PROGRESS {
                                    (best, since) = (way, 0);
                                } else {
                                    since += 1;
                                }
                                longest = longest.max(since);
                                if since > STALL_STEPS {
                                    stuck.push(format!(
                                        "{} Lauf {lane} {from} → {to}, Versatz {offset}, \
                                         {degrees}°, {} m/s: {state:?}",
                                        st.lower_key,
                                        mini.speed(run)
                                    ));
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    eprintln!(
        "{runs} Wege, {falls} Stürze, {} hängen, längste Zeit ohne Fortschritt \
         {longest} Schritte",
        stuck.len()
    );
    assert_eq!(falls, 0, "von der Treppe gefallen");
    assert!(stuck.is_empty(), "{}", stuck.join("\n"));
}

/// Jede Öffnung in beide Richtungen, gehend und rennend: gerade und mit fest
/// gehaltener Richtung 30° schräg, sodass die Kapsel am Türrahmen entlang muss.
#[test]
fn mini_alle_tueren() {
    let problems = doors(Mini::new());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Rumpf von [`mini_alle_tueren`]; gibt die Verstöße zurück.
fn doors(mut mini: Mini) -> Vec<String> {
    let openings = mini.gb.openings.clone();
    assert!(openings.len() >= 60, "{} Öffnungen", openings.len());
    let mut problems = Vec::new();
    let mut worst = (0, String::new());
    for o in &openings {
        let c = vec3(o.center());
        let through = match o.edge.axis {
            WallAxis::AlongX => Vec3::Z,
            WallAxis::AlongZ => Vec3::X,
        };
        for normal in [through, -through] {
            for degrees in [0.0_f32, 30.0, -30.0] {
                for run in [false, true] {
                    let label = format!(
                        "{} | {} nach {normal}, {degrees}°, {} m/s",
                        o.a_key,
                        o.b_key,
                        mini.speed(run)
                    );
                    let mut state = match mini.stand(c - normal * 0.6) {
                        Ok(state) => state,
                        Err(e) => {
                            problems.push(format!("{label}: {e}"));
                            continue;
                        }
                    };
                    let wish = Quat::from_rotation_y(degrees.to_radians()) * normal;
                    // Durch ist, wer die Wand ganz hinter sich hat.
                    let (mut best, mut since, mut longest) = (f32::MIN, 0, 0);
                    let mut steps = 0;
                    while best < 0.42 {
                        let report = mini.step(&mut state, wish, run);
                        steps += 1;
                        let depth = (state.foot - c).dot(normal);
                        if depth > best + PROGRESS {
                            (best, since) = (depth, 0);
                        } else {
                            since += 1;
                        }
                        longest = longest.max(since);
                        if since > STALL_STEPS || !report.grounded {
                            problems.push(format!("{label}: hängt oder fällt, {state:?}"));
                            break;
                        }
                    }
                    if longest > worst.0 {
                        worst = (longest, format!("{label}, {steps} Schritte"));
                    }
                }
            }
        }
    }
    eprintln!(
        "{} Öffnungen, längste Zeit ohne Fortschritt {} Schritte: {}",
        openings.len(),
        worst.0,
        worst.1
    );
    problems
}

/// Nav-Kacheln aller Orte und der Weg darin.
struct Tiles(BTreeMap<TileId, NavMeshData>);

impl Tiles {
    fn new(nav: &NavInput) -> Self {
        let settings = NavSettings::default();
        let build = |t: &city_graybox::NavTile| {
            let mesh = GridBackend.build(&t.input, &settings).unwrap();
            (t.tile, mesh)
        };
        Self(nav.tiles.iter().map(build).collect())
    }

    fn path(&self, tile: TileId, from: city_nav::Vec3, to: city_nav::Vec3) -> Vec<Vec3> {
        let settings = NavSettings::default();
        let agent = AgentShape {
            radius: settings.agent_radius,
            height: settings.agent_height,
        };
        let path = GridBackend
            .find_path(&self.0[&tile], from, to, &agent)
            .unwrap_or_else(|| panic!("kein Weg in {tile:?}: {from:?} → {to:?}"));
        path.points.iter().map(|&p| vec3(p)).collect()
    }
}

/// Mitte eines Orts, auf die nächste begehbare Stelle gelegt.
fn middle(tiles: &Tiles, space: &Space) -> city_nav::Vec3 {
    let r = space.rect;
    let center = city_graybox::coords::mm_to_world([
        (r.x0 + r.x1) / 2,
        floor_elevation_mm(space.floor),
        (r.y0 + r.y1) / 2,
    ]);
    GridBackend
        .nearest_walkable(&tiles.0[&TileId(space.place.raw())], center)
        .unwrap()
}

/// [`middle`] des Orts `key`.
pub fn middle_of(key: &str) -> Vec3 {
    let reg = registry();
    let (def, layout) = (reg.district("mini"), reg.district_layout("mini"));
    let (def, layout) = (def.unwrap(), layout.unwrap());
    let (gb, furn) = city_graybox::furnish_registry(&reg, "mini").unwrap();
    let nav = city_graybox::nav_input(def, layout, &gb, &furn);
    let (spaces, _) = city_graybox::spaces(def, layout);
    let space = spaces.iter().find(|s| s.key == key).unwrap();
    vec3(middle(&Tiles::new(&nav), space))
}

/// Ein einziger Weg durch alle Orte und zurück, über die Portale der
/// Navigation: jede Verbindung des Baums hin und her, gehend und rennend.
#[test]
fn mini_rundgang() {
    let problems = round_trip(Mini::new());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Rumpf von [`mini_rundgang`]; gibt die Verstöße zurück.
fn round_trip(mut mini: Mini) -> Vec<String> {
    let tiles = Tiles::new(&mini.nav);
    let spaces: BTreeMap<PlaceId, Space> =
        mini.spaces.iter().map(|s| (s.place, s.clone())).collect();
    let middles: BTreeMap<PlaceId, city_nav::Vec3> = spaces
        .iter()
        .map(|(&p, s)| (p, middle(&tiles, s)))
        .collect();
    // Teilstücke in Gehreihenfolge: (Beschriftung, Wegpunkte).
    let mut legs: Vec<(String, Vec<Vec3>)> = Vec::new();
    let mut seen = BTreeSet::new();
    let first = *spaces.keys().next().unwrap();
    tour(&mini.nav, &tiles, &middles, first, &mut seen, &mut legs);
    assert_eq!(seen.len(), spaces.len(), "alle Orte erreichbar");

    let start = vec3(middles[&first]);
    let mut problems = Vec::new();
    for run in [false, true] {
        // Rennend bei 1:15 (3,75 m/s) kreist die Steuerung des Tests sonst um die
        // Punkte: Der Wendekreis wächst mit dem Quadrat des Tempos (Notiz 0038).
        mini.reached = if mini.speed(run) > 3.5 { 0.2 } else { REACHED };
        let mut state = mini.stand(start).unwrap();
        let (mut steps, mut airborne, mut meters, mut drop) = (0, 0, 0.0, 0.0_f32);
        let mut worst = Trace::default();
        for (label, path) in &legs {
            let label = format!("{label}, {} m/s", mini.speed(run));
            let end = *path.last().unwrap();
            meters += length(path);
            // Umkehren aus dem Stand: Beim Bremsen gibt es keinen Fortschritt.
            state.velocity = Vec3::ZERO;
            match mini.follow(&mut state, path, run, |_, _| {}) {
                Ok(t) => {
                    steps += t.steps;
                    airborne += t.airborne;
                    // Rennend läuft die Kapsel am Fuß mancher Treppe über die
                    // Seitenkante der Rampe, dort bis 62 mm hoch.
                    if t.airborne > 0 && !(run && t.drop < 0.1) {
                        problems.push(format!(
                            "{label}: {} Schritte ohne Boden, {:.3} m tief",
                            t.airborne, t.drop
                        ));
                    }
                    drop = drop.max(t.drop);
                    if t.stall > worst.stall {
                        worst = t;
                    }
                    let off = state.foot - end;
                    if off.with_y(0.0).length() > 0.3 || off.y.abs() > 0.1 {
                        problems.push(format!("{label}: endet bei {} statt {end}", state.foot));
                    }
                }
                Err(e) => {
                    problems.push(format!("{label}: {e}"));
                    state = WalkState::at(end + Vec3::Y * 0.06);
                }
            }
        }
        let secs = steps as f32 / HZ;
        eprintln!(
            "{} Orte, {} Teilstücke, {meters:.0} m in {secs:.0} s ({:.3} m/s), {airborne} \
             Schritte ohne Boden (höchstens {drop:.3} m tief), längste Zeit ohne \
             Fortschritt {} Schritte bei {}",
            seen.len(),
            legs.len(),
            meters / secs,
            worst.stall,
            worst.stall_at
        );
        if meters / secs < mini.speed(run) * 0.85 {
            problems.push(format!("zu langsam: {} m/s", meters / secs));
        }
    }
    problems
}

/// Treppen, Türen und Rundgang im Tempo der beiden anderen Vergleichsstufen von
/// `--x1`, mit denselben Grenzen.
///
/// Nur für den Vergleich (Notiz 0038), nicht in der CI:
/// `cargo test --release -p city_view mini_stufen_x1 -- --ignored --nocapture`.
#[test]
#[ignore = "nur für den Vergleich der Stufen (Notiz 0038)"]
fn mini_stufen_x1() {
    let game = TimeScale::X1.ticks_per_real_second().unwrap();
    let others = args::X1_STEPS.into_iter().filter(|&n| n != game);
    let mut problems = Vec::new();
    for x1 in others {
        for (what, walk) in [
            ("Treppen", stairs as fn(Mini) -> Vec<String>),
            ("Türen", doors),
            ("Rundgang", round_trip),
        ] {
            let found = walk(Mini::with(player::walk_config(x1)));
            eprintln!("--x1 {x1}, {what}: {} Verstöße", found.len());
            let found = found.iter().map(|p| format!("--x1 {x1}, {what}: {p}"));
            problems.extend(found);
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Tiefensuche ab der Mitte von `place`: je noch nicht besuchtem Nachbarn hin,
/// weiter und zurück.
fn tour(
    nav: &NavInput,
    tiles: &Tiles,
    middles: &BTreeMap<PlaceId, city_nav::Vec3>,
    place: PlaceId,
    seen: &mut BTreeSet<PlaceId>,
    legs: &mut Vec<(String, Vec<Vec3>)>,
) {
    seen.insert(place);
    for p in &nav.portals {
        let next = match (p.a == place, p.b == place) {
            (true, _) => p.b,
            (_, true) => p.a,
            _ => continue,
        };
        if seen.contains(&next) || p.points.is_empty() {
            continue;
        }
        let key = |place| &nav.tile(place).unwrap().key;
        let leave = |points: &[&NavPoint], from: PlaceId, to: PlaceId| {
            // Treppen haben im unteren Ort zwei Punkte: Hinauf zählt der obere
            // auf Lauf 2, dann die Lochkante und der Austritt.
            let handover: Vec<Vec3> = points.iter().map(|p| vec3(nav_point_world(p))).collect();
            let tile = |p: PlaceId| TileId(p.raw());
            let (first, last) = (points[0], points[points.len() - 1]);
            let mut path = tiles.path(tile(from), middles[&from], nav_point_world(first));
            path.extend(handover);
            path.extend(tiles.path(tile(to), nav_point_world(last), middles[&to]));
            path
        };
        let mut there: Vec<&NavPoint> = match p.kind {
            EdgeKind::Stairs => p.points[1..].iter().collect(),
            _ => p.points.iter().collect(),
        };
        // Die Punkte stehen von a nach b, bei Treppen von unten nach oben.
        let starts_here = there[0].tile == Some(TileId(place.raw()));
        if !starts_here {
            there.reverse();
        }
        let back: Vec<&NavPoint> = there.iter().rev().copied().collect();
        legs.push((
            format!("{} → {}", key(place), key(next)),
            leave(&there, place, next),
        ));
        tour(nav, tiles, middles, next, seen, legs);
        legs.push((
            format!("{} → {}", key(next), key(place)),
            leave(&back, next, place),
        ));
    }
}

/// Die Lücken zwischen den Häusern (Issue #295). In die beiden Gassen neben Haus B geht es vom
/// Gehweg hinunter aufs Gelände bis vor das Hoftor, das hält, und zurück. Die Lücken zwischen den
/// Läden sind schon am Gehweg zu. Wer doch über den Rand des Geländes läuft, kommt zurück.
#[test]
fn mini_gelaende() {
    let mut mini = Mini::new();
    let ground = graybox::GROUND_TOP_MM as f32 * MM;
    let mut plans: BTreeMap<String, PlanRect> = BTreeMap::new();
    for b in &mini.gb.boxes {
        if let (Some(name), 0) = (&b.building, b.floor) {
            plans
                .entry(name.clone())
                .and_modify(|r| *r = r.union_bounds(&b.plan()))
                .or_insert_with(|| b.plan());
        }
    }
    let street = mini.streets[0];
    let street_mid = (street.y0 + street.y1) / 2;
    let mut gaps = Vec::new();
    for (a, ra) in &plans {
        for (b, rb) in &plans {
            let width = rb.x0 - ra.x1;
            let (z0, z1) = (ra.y0.max(rb.y0), ra.y1.min(rb.y1));
            if (700..4_000).contains(&width) && z0 < z1 {
                gaps.push((format!("{a} | {b}"), (ra.x1 + rb.x0) / 2, z0, z1));
            }
        }
    }
    eprintln!("Lücken: {gaps:?}");
    assert!(gaps.len() >= 3, "{gaps:?}");
    let mut alleys = 0;
    for (label, x, z0, z1) in &gaps {
        // Gehweg vorn, Hof oder Gelände hinten.
        let north = *z1 < street_mid;
        let (front, ahead) = if north {
            (z1 + 1_200, Vec3::NEG_Z)
        } else {
            (z0 - 1_200, Vec3::Z)
        };
        let at = |z: i32, y: f32| Vec3::new(mm_to_meters(*x), y, mm_to_meters(z));
        for run in [false, true] {
            if !north {
                // Gegen Tor und Verteilerkasten, auch schräg: Hinter die Wand kommt er nie.
                // Davor kann ein Stück Kulisse stehen, deshalb von der Fahrbahn aus.
                let start = at(front, 0.0) - ahead * 2.5;
                for degrees in [-30.0_f32, -15.0, 0.0, 15.0, 30.0] {
                    let mut state = mini.stand(start).unwrap_or_else(|e| panic!("{label}: {e}"));
                    let wish = Quat::from_rotation_y(degrees.to_radians()) * ahead;
                    for _ in 0..(6.0 * HZ) as u32 {
                        mini.step(&mut state, wish, run);
                    }
                    // Durch eine Ladentür darf er, hinter die Häuser nicht.
                    let way = (state.foot - at(*z0, 0.0)).dot(ahead);
                    let [px, pz] = [state.foot.x, state.foot.z].map(|v| (v / MM) as i32);
                    let indoors = plans.values().any(|r| r.contains_point(px, pz));
                    assert!(way < 0.0 || indoors, "{label}, {degrees}°: {}", state.foot);
                }
                continue;
            }
            alleys += 1;
            let inside = at((z0 + z1) / 2, ground);
            let gate = at(z0 + 600, ground);
            let mut state = mini
                .stand(at(front, 0.0))
                .unwrap_or_else(|e| panic!("{label}: {e}"));
            let mut lowest = f32::MAX;
            let trace = mini
                .follow(&mut state, &[inside, gate], run, |_, p| {
                    lowest = lowest.min(p.y)
                })
                .unwrap_or_else(|e| panic!("{label} hin: {e}"));
            assert_eq!(trace.airborne, 0, "{label} hin");
            assert!((lowest - ground).abs() <= 5.0 * MM, "{label}: {lowest}");
            // Drei Sekunden gegen das Tor: In den Hof kommt er nicht.
            for _ in 0..(3.0 * HZ) as u32 {
                mini.step(&mut state, ahead, run);
            }
            assert!(state.foot.z > mm_to_meters(*z0), "{label}: {}", state.foot);
            // Umkehren aus dem Stand: Beim Bremsen gibt es keinen Fortschritt.
            state.velocity = Vec3::ZERO;
            let home = [inside, at(front, 0.0)];
            let trace = mini
                .follow(&mut state, &home, run, |_, _| {})
                .unwrap_or_else(|e| panic!("{label} zurück: {e}"));
            assert_eq!(trace.airborne, 0, "{label} zurück");
            assert!(state.foot.y.abs() <= 5.0 * MM, "{label}: {}", state.foot);
            eprintln!(
                "{label}, {} m/s: tiefster Fuß {lowest:.4}, längste Zeit ohne Fortschritt {}",
                mini.speed(run),
                trace.stall
            );
        }
    }
    assert_eq!(alleys, 4, "zwei Gassen, gehend und rennend");

    // Hinter dem Hofzaun nach Norden über den Rand des Geländes. Zu Fuß kommt dort niemand mehr
    // hin; das Netz bleibt trotzdem.
    let from = Vec3::new(20.0, ground, -21.0);
    let mut state = WalkState::at(from + Vec3::Y * 0.06);
    let mut resets = 0;
    for _ in 0..(30.0 * HZ) as u32 {
        let edge = state.foot;
        if mini.step(&mut state, Vec3::NEG_Z, true).reset {
            resets += 1;
            assert!(edge.y < -7.0, "{edge}");
            assert_eq!(state.foot, state.last_safe);
            break;
        }
    }
    assert_eq!(resets, 1, "nicht zurückgesetzt: {state:?}");
    // Der letzte sichere Punkt darf auf der gerundeten Kante liegen.
    assert!((state.foot.y - ground).abs() < 0.1, "{}", state.foot);
    let back = state.foot + Vec3::Z * 2.0;
    mini.follow(&mut state, &[back], false, |_, _| {}).unwrap();
}

/// Der Startpunkt des Spielers ist frei, und geradeaus geht es durch die Tür in
/// die Bruchbude.
#[test]
fn mini_startpunkt() {
    let mut mini = Mini::new();
    let mut state = mini.stand(player::START_FOOT).unwrap();
    let wish = wish_from_yaw(player::START_YAW, 1.0, 0.0);
    for _ in 0..HZ as u32 {
        assert!(mini.step(&mut state, wish, false).grounded);
    }
    let flat = mini.spaces.iter().find(|s| {
        let [x, z] = [state.foot.x, state.foot.z].map(|v| (v * 1000.0) as i32);
        s.floor == 0 && s.rect.contains_point(x, z)
    });
    assert_eq!(flat.unwrap().key, "a_flat_2_room");
}

/// Offene Sperren ändern nichts: Mit und ohne ihre Flächen ist jeder Schritt eines
/// Irrlaufs bitgleich.
#[test]
fn offene_sperren_bitgleich() {
    let mut worlds = [true, false].map(|faces| Mini::build(WalkConfig::default(), faces));
    let [with, without] = [0, 1].map(|i| {
        let world = worlds[i].app.world_mut();
        world.query::<&LockFace>().iter(world).count()
    });
    assert_eq!((with, without), (worlds[0].gb.openings.len(), 0));
    let tiles = Tiles::new(&worlds[0].nav);
    let (mut steps, mut other) = (0_u32, 0_u32);
    for space in worlds[0].spaces.clone() {
        let start = vec3(middle(&tiles, &space)) + Vec3::Y * 0.06;
        let mut seed = splitmix64(u64::from(space.place.raw()));
        let mut state = WalkState::at(start);
        for _ in 0..60 {
            seed = splitmix64(seed);
            let wish = Quat::from_rotation_y(((seed % 360) as f32).to_radians()) * Vec3::X;
            for _ in 0..16 + (seed >> 40) % 80 {
                let mut without = state;
                worlds[0].step(&mut state, wish, (seed >> 32) & 1 == 1);
                worlds[1].step(&mut without, wish, (seed >> 32) & 1 == 1);
                steps += 1;
                other += u32::from(state != without);
            }
        }
    }
    assert!(steps > 200_000, "{steps}");
    assert_eq!(other, 0, "von {steps} Schritten");
}

/// Wegpunkte durch die Orte `keys`, die nacheinander aneinander grenzen, bis `goal`
/// (Grundriss, auf die nächste begehbare Stelle gelegt).
pub fn route(keys: &[&str], goal: Vec3) -> Vec<Vec3> {
    let reg = registry();
    let (def, layout) = (reg.district("mini"), reg.district_layout("mini"));
    let (gb, furn) = city_graybox::furnish_registry(&reg, "mini").unwrap();
    let (def, layout) = (def.unwrap(), layout.unwrap());
    let nav = city_graybox::nav_input(def, layout, &gb, &furn);
    let (spaces, _) = city_graybox::spaces(def, layout);
    let tiles = Tiles::new(&nav);
    let place = |key: &str| layout.place_id(key).unwrap();
    let tile = |key: &str| TileId(place(key).raw());
    let first = spaces.iter().find(|s| s.key == keys[0]).unwrap();
    let mut at = middle(&tiles, first);
    let mut path = vec![vec3(at)];
    for pair in keys.windows(2) {
        let [from, to] = [place(pair[0]), place(pair[1])];
        let portal = nav
            .portals
            .iter()
            .find(|p| [p.a, p.b] == [from, to] || [p.a, p.b] == [to, from]);
        let mut points: Vec<_> = portal.unwrap().points.iter().map(nav_point_world).collect();
        if portal.unwrap().a != from {
            points.reverse();
        }
        path.extend(tiles.path(tile(pair[0]), at, points[0]));
        path.extend(points.iter().map(|&p| vec3(p)));
        at = points[points.len() - 1];
    }
    let last = tile(keys[keys.len() - 1]);
    let goal = city_nav::Vec3::new(goal.x, goal.y, goal.z);
    let goal = GridBackend.nearest_walkable(&tiles.0[&last], goal).unwrap();
    path.extend(tiles.path(last, at, goal));
    path
}

/// Den festen Gang der Messung kann auch ein Spieler gehen, hin und zurück, ohne irgendwo
/// hängen zu bleiben. Sonst führte er durch eine Wand oder ein Möbel.
#[test]
fn messgang_ist_begehbar() {
    let mut mini = Mini::new();
    let mut way: Vec<Vec3> = crate::measure::stroll::WAY
        .iter()
        .map(|p| Vec3::new(p.x, 0.0, p.y))
        .collect();
    let mut state = mini.stand(way[0]).unwrap();
    for _ in 0..2 {
        mini.follow(&mut state, &way, false, |_, to| {
            assert!(to.y.abs() < 0.1, "{to}");
        })
        .unwrap();
        way.reverse();
    }
}

/// Irrlauf: In jedem Ort wechselt ein Spieler zufällig die Richtung und läuft
/// so an Wände, Möbel, Treppen und durch Türen. Er darf sich nirgends
/// festlaufen: Aus jeder Lage führt eine von acht Richtungen heraus. Den Rand des
/// Geländes erreicht er nicht, Zäune, Tore und Schranken halten ihn auf (Issue #295).
#[test]
fn mini_irrlauf() {
    const ROUNDS: u64 = 2;
    const TURNS: u64 = 60;
    let mut mini = Mini::new();
    let rim = graybox::ground_boxes(&mini.gb)
        .iter()
        .map(|&[min, max]| Rect::new(min[0], min[2], max[0], max[2]))
        .reduce(|a, b| a.union(b))
        .unwrap();
    let tiles = Tiles::new(&mini.nav);
    let spaces = mini.spaces.clone();
    let mut problems = Vec::new();
    let (mut steps, mut falls, mut rims) = (0_u32, 0_u32, 0_u32);
    let mut longest = (0_u32, Vec3::ZERO);
    for space in &spaces {
        let start = vec3(middle(&tiles, space));
        for round in 0..ROUNDS {
            let mut state = mini.stand(start).unwrap();
            let mut seed = splitmix64(u64::from(space.place.raw()) * 1_000 + round);
            let mut air = 0;
            for _ in 0..TURNS {
                seed = splitmix64(seed);
                let wish = Quat::from_rotation_y(((seed % 360) as f32).to_radians()) * Vec3::X;
                let run = (seed >> 32) & 1 == 1;
                for _ in 0..16 + (seed >> 40) % 80 {
                    let report = mini.step(&mut state, wish, run);
                    steps += 1;
                    if report.reset {
                        let p = state.foot.xz();
                        let inner = Rect::from_center_size(rim.center(), rim.size() - 1.0);
                        if inner.contains(p) {
                            problems.push(format!("{}: Loch bei {}", space.key, state.foot));
                        }
                        rims += 1;
                        // Weiter von vorn, sonst liefe er gleich wieder hinab.
                        state = mini.stand(start).unwrap();
                        air = 0;
                    } else if report.grounded {
                        air = 0;
                    } else {
                        falls += u32::from(air == 0);
                        air += 1;
                        // Der Sturz über den Rand zählt nicht.
                        if air > longest.0 && state.foot.y > -3.1 {
                            longest = (air, state.foot);
                        }
                    }
                }
                let free = (0..8).any(|i| {
                    let mut probe = state;
                    if probe.ground.is_some() {
                        probe.velocity = Vec3::ZERO;
                    }
                    let turn = Quat::from_rotation_y((i as f32 * 45.0).to_radians());
                    (0..64).any(|_| {
                        mini.step(&mut probe, turn * Vec3::X, false);
                        (probe.foot - state.foot).length() > 0.2
                    })
                });
                if !free {
                    problems.push(format!("{}: sitzt fest, {state:?}", space.key));
                    break;
                }
            }
        }
    }
    eprintln!(
        "{} Orte, {steps} Schritte, {falls} Mal in der Luft, höchstens {} Schritte bei {}, \
         {rims} Mal über den Rand",
        spaces.len(),
        longest.0,
        longest.1
    );
    assert_eq!(rims, 0, "über den Rand");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
