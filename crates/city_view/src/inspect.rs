//! Bewohner unter der Maus oder dem Fadenkreuz (Issue #124).
//!
//! Je Frame wählt [`select`] einen Bewohner ([`Inspected`]): im Beobachter den
//! unter dem Mauszeiger, in First-Person den in der Bildmitte, sonst den
//! Verfolgten. Unten rechts steht dann, wer das ist, was er tut und wohin er
//! will (`city_scene::agent_field`), mit Spieler ohne LOD und IDs, solange die Werte (`F7`)
//! zu sind. Taste `L` schaltet das Feld mit den Namen ab, und unter der offenen Tasche
//! fehlt es. Sein Weg liegt als Linie im Viertel ([`draw_path`]).
//!
//! Zeigen ändert nichts: Hier wird nur gelesen, den Fokus setzt erst das
//! Folgen (`camera`).
//!
//! Aufnahmen zeigen das nur mit `--info`, dann ohne Maus.

use bevy::prelude::*;
use city_core::AgentId;
use city_scene::{PathAhead, Scene, agent_field, path_ahead, scene_time};

use crate::act::Doing;
use crate::agents::{CAPSULE_RADIUS, capsule_shown};
use crate::bridge::{Clockwork, Content, CurrentScene, Sim};
use crate::camera::{FlyCam, Follow, ViewWindow};
use crate::carry::Bag;
use crate::doors::Doors;
use crate::figures::show::Figures;
use crate::graybox::{Occluders, ViewCut};
use crate::hud::{HELP_WIDTH, HudRoot, LABEL_SIZE, Labels, MARGIN, Panels, text_box};
use crate::keys::KeySet;
use crate::player::ViewMode;

/// So weit reicht das Zeigen (Meter): mit der Maus über das ganze Viertel, zu
/// Fuß so weit wie die Namen.
const CURSOR_RANGE: f32 = 150.0;
const CENTRE_RANGE: f32 = crate::hud::LABEL_RANGE;
/// Mindestens dieser Anteil des Abstands zählt neben der Achse noch als Treffer.
/// Aus der Übersicht ist eine Kapsel nur wenige Pixel breit.
const TOLERANCE: f32 = 0.01;
/// So lange zählt der Mauszeiger beim Folgen nach der letzten Bewegung
/// (Sekunden Echtzeit): Zeit genug für `F`, aber kein vergessener Zeiger.
const CURSOR_COUNTS: f32 = 2.0;

/// Wen das Feld unten rechts beschreibt.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inspected {
    pub agent: Option<AgentId>,
    /// Maus oder Fadenkreuz liegen auf ihm; sonst ist er der Verfolgte.
    pub hit: bool,
}

/// Was beim Start feststeht.
#[derive(Resource, Clone, Copy, Debug)]
pub struct InspectRules {
    /// Auch in Aufnahmen (`--info`).
    pub captures: bool,
    /// Der Mauszeiger zählt. In der Messung nicht: Dort läge er, wo er zufällig
    /// liegen blieb.
    pub cursor: bool,
}

/// Feld unten rechts.
#[derive(Component)]
struct AgentField;

pub struct InspectPlugin(pub InspectRules);

impl Plugin for InspectPlugin {
    fn build(&self, app: &mut App) {
        // `Inspected` legt `KeysPlugin` an, denn `F` liest es.
        // Nach Kamera, Schnitt und Türen dieses Frames: Das Feld passt so zum
        // Bild, das er zeigt.
        app.insert_resource(self.0)
            .init_resource::<Occluders>()
            .init_resource::<Figures>()
            .add_systems(
                Update,
                (select, show_field)
                    .chain()
                    .after(KeySet)
                    .after(crate::doors::update),
            );
    }
}

/// Nächste Punkte der Strecken `o → o + dir·range` und `a → b`: Weg auf der
/// ersten und Punkt auf der zweiten. `dir` hat Länge 1, `a → b` eine Länge.
fn closest(o: Vec3, dir: Vec3, range: f32, a: Vec3, b: Vec3) -> (f32, Vec3) {
    let (ab, oa) = (b - a, a - o);
    let (len2, along) = (ab.length_squared(), dir.dot(ab));
    let denom = len2 - along * along;
    // Parallel ist jeder Punkt gleich nah; dann gilt der Anfang.
    let s = if denom > 1e-6 {
        ((along * dir.dot(oa) - ab.dot(oa)) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let t = dir.dot(oa + ab * s).clamp(0.0, range);
    let s = ((dir * t - oa).dot(ab) / len2).clamp(0.0, 1.0);
    (t, a + ab * s)
}

/// Bewohner, auf den der Strahl zeigt, höchstens `range` weit. Es zählen nur
/// gezeigte, die keine Wand, Decke oder Tür verdeckt. Wer wirklich im Strahl
/// steht, geht vor, der nächste zuerst. Daneben gilt [`TOLERANCE`], und es gewinnt,
/// wer im Bild am nächsten am Strahl ist.
pub fn pick(
    origin: Vec3,
    dir: Dir3,
    range: f32,
    scene: &Scene,
    cut: &ViewCut,
    walls: &Occluders,
    figures: &Figures,
) -> Option<AgentId> {
    // Abstand vom Strahl im Bild (0 = Treffer), Weg, wer, Punkt.
    let mut found: Vec<(f32, f32, AgentId, Vec3)> = Vec::new();
    for v in scene.agents.iter().filter(|v| capsule_shown(cut, v)) {
        let (a, b) = figures.body(v).axis;
        let (way, near) = closest(origin, *dir, range, a, b);
        let on_ray = origin + dir * way;
        let off = on_ray.distance(near);
        let missed = off > CAPSULE_RADIUS;
        if off <= CAPSULE_RADIUS.max(TOLERANCE * way) {
            // Sichtbar sein muss, worauf man zeigt.
            found.push(if missed {
                (off / way, way, v.agent, near)
            } else {
                (0.0, way, v.agent, on_ray)
            });
        }
    }
    found.sort_by(|a, b| {
        (a.0.total_cmp(&b.0))
            .then(a.1.total_cmp(&b.1))
            .then(a.2.cmp(&b.2))
    });
    let seen = |p: Vec3| !walls.blocks(cut, origin, p);
    found.into_iter().find(|f| seen(f.3)).map(|f| f.2)
}

/// Wählt den Bewohner des Frames.
#[allow(clippy::too_many_arguments)]
fn select(
    time: Res<Time<Real>>,
    rules: Res<InspectRules>,
    mode: Res<ViewMode>,
    clock: Res<Clockwork>,
    scene: Res<CurrentScene>,
    follow: Res<Follow>,
    (cut, walls, figures): (Res<ViewCut>, Res<Occluders>, Res<Figures>),
    doors: Option<Res<Doors>>,
    window: ViewWindow,
    cam: Single<(&Transform, Option<&Camera>), With<FlyCam>>,
    mut pointer: Local<(Option<Vec2>, f32)>,
    mut inspected: ResMut<Inspected>,
) {
    if clock.held && !rules.captures {
        return;
    }
    let (tf, camera) = *cam;
    let cursor = window.and_then(|w| w.cursor_position());
    // Beim Folgen zieht das Bild unter dem Zeiger vorbei. Er zählt nur kurz nach
    // einer Bewegung; sonst träfe er Fremde, und das nächste `F` spränge zu
    // ihnen, statt aufzuhören.
    let (last, resting) = &mut *pointer;
    *resting += time.delta_secs();
    if *last != cursor {
        *resting = 0.0;
    }
    if follow.is_changed() {
        *resting = CURSOR_COUNTS;
    }
    *last = cursor;
    let counts = follow.agent.is_none() || *resting < CURSOR_COUNTS;
    // Eine Serie kennt den Spieler nur aus `fp:`, wie die Türen.
    let first_person = if clock.held {
        doors.is_some_and(|d| d.viewer.is_some())
    } else {
        *mode == ViewMode::FirstPerson
    };
    let ray = if first_person {
        Some((tf.translation, tf.forward(), CENTRE_RANGE))
    } else if clock.held || !rules.cursor {
        None
    } else {
        cursor
            .filter(|_| counts)
            .zip(camera)
            .and_then(|(at, camera)| {
                // Die Kamera hat kein Elternteil; `GlobalTransform` hinge einen
                // Frame nach.
                let ray = camera.viewport_to_world(&GlobalTransform::from(*tf), at);
                ray.ok().map(|r| (r.origin, r.direction, CURSOR_RANGE))
            })
    };
    let hit =
        ray.and_then(|(eye, dir, range)| pick(eye, dir, range, &scene.0, &cut, &walls, &figures));
    inspected.set_if_neq(Inspected {
        agent: hit.or(follow.agent),
        hit: hit.is_some(),
    });
}

/// Startup (nach `hud::spawn`): das leere Feld unten rechts.
pub fn spawn(mut commands: Commands, root: Res<HudRoot>, labels: Res<Labels>) {
    // Rechts neben der offenen Tastenliste; in schmalen Fenstern bricht der Text um.
    let row = Node {
        position_type: PositionType::Absolute,
        left: px(2.0 * MARGIN + HELP_WIDTH),
        right: px(MARGIN),
        bottom: px(MARGIN),
        justify_content: JustifyContent::FlexEnd,
        ..default()
    };
    commands.spawn((row, ChildOf(root.0))).with_child((
        AgentField,
        Text::new(""),
        TextFont {
            font: labels.font.clone().into(),
            font_size: FontSize::Px(LABEL_SIZE),
            ..default()
        },
        TextColor(Color::WHITE),
        Node {
            padding: UiRect::axes(px(8), px(4)),
            ..default()
        },
        text_box(),
        GlobalZIndex(10),
        Visibility::Hidden,
    ));
}

fn show_field(
    inspected: Res<Inspected>,
    labels: Res<Labels>,
    sim: Res<Sim>,
    content: Res<Content>,
    (doing, panels): (Option<Res<Doing>>, Option<Res<Panels>>),
    (mode, bag): (Res<ViewMode>, Option<Res<Bag>>),
    mut fields: Query<(&mut Text, &mut Visibility), With<AgentField>>,
) {
    let details = doing.is_none() || panels.is_some_and(|p| p.values);
    // Die Tasche liegt an derselben Stelle.
    let covered = *mode == ViewMode::FirstPerson && bag.is_some_and(|b| b.open);
    let lines = inspected
        .agent
        .filter(|_| labels.on && !covered)
        .and_then(|id| agent_field(&sim.0, &content.registry, &content.layout, id, details));
    for (mut text, mut vis) in &mut fields {
        let Some(lines) = &lines else {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        };
        let now = lines.join("\n");
        if text.0 != now {
            text.0 = now;
        }
        vis.set_if_neq(Visibility::Inherited);
    }
}

/// Linien zum gewählten Bewohner.
#[derive(Default, Reflect, GizmoConfigGroup)]
struct InspectGizmos;

/// Laufende Kante und, blasser, die Kanten danach.
const WALKED: Color = Color::srgb(1.0, 0.78, 0.05);
const PLANNED: Color = Color::srgba(1.0, 0.78, 0.05, 0.4);
/// Linienbreite (Pixel) und Höhe über dem Boden (Meter).
const LINE_WIDTH: f32 = 3.0;
const LINE_HEIGHT: f32 = 0.1;
/// So viele Frames lang wird am Anfang eine unsichtbare Linie gezeichnet. Damit
/// entsteht die Pipeline beim Start und nicht, wenn der erste Weg erscheint, in
/// einer Messung also vor dem Messfenster. So hält es auch die Sonne mit ihren Schatten.
pub const WARM_UP_FRAMES: u32 = 60;

/// Zeichnet den Weg, nur im Beobachter: Zu Fuß sähe man Fremde durch Wände. Eigenes Plugin, denn es braucht Bevys Gizmos.
pub struct PathPlugin;

impl Plugin for PathPlugin {
    fn build(&self, app: &mut App) {
        let config = GizmoConfig {
            line: GizmoLineConfig {
                width: LINE_WIDTH,
                ..default()
            },
            // Durch Wände und Böden zu sehen.
            depth_bias: -1.0,
            ..default()
        };
        app.insert_gizmo_config(InspectGizmos, config)
            .add_systems(Update, draw_path.after(select));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_path(
    inspected: Res<Inspected>,
    labels: Res<Labels>,
    clock: Res<Clockwork>,
    (mode, doors): (Res<ViewMode>, Option<Res<Doors>>),
    (sim, content): (Res<Sim>, Res<Content>),
    scene: Res<CurrentScene>,
    mut frame: Local<u32>,
    mut gizmos: Gizmos<InspectGizmos>,
) {
    let mut draw = |path: PathAhead, walked: Color, planned: Color| {
        for (line, color) in [(path.walked, walked), (path.planned, planned)] {
            if line.len() > 1 {
                let points = line.iter().map(|p| Vec3::new(p.x, p.y + LINE_HEIGHT, p.z));
                gizmos.linestrip(points, color);
            }
        }
    };
    if *frame < WARM_UP_FRAMES && !clock.held {
        *frame += 1;
        let line = vec![
            city_core::Vec3::new(0.0, 0.0, 0.0),
            city_core::Vec3::new(1.0, 0.0, 0.0),
        ];
        let path = PathAhead {
            walked: line,
            planned: Vec::new(),
        };
        draw(path, Color::NONE, Color::NONE);
    }
    // Ein Bild aus den Augen des Spielers kennt eine Serie nur an `viewer`.
    let on_foot = match clock.held {
        true => doors.is_some_and(|d| d.viewer.is_some()),
        false => *mode == ViewMode::FirstPerson,
    };
    let Some(id) = inspected.agent.filter(|_| labels.on && !on_foot) else {
        return;
    };
    // In der Außenwelt und in der Tram ist er nicht in der Szene.
    if let Some(v) = scene.0.agents.iter().find(|v| v.agent == id) {
        let t = scene_time(sim.0.now(), clock.fraction());
        draw(path_ahead(&sim.0, &content.layout, v, t), WALKED, PLANNED);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::agents::{Body, capsule_axis, tests::visual};
    use crate::camera::CamPoint;
    use crate::doors::tests::drawn_app;
    use crate::graybox::{GrayPart, Look};
    use crate::player::Player;
    use crate::player::tests::tap;
    use bevy::camera::RenderTargetInfo;
    use bevy::gizmos::GizmoHandles;
    use bevy::window::PrimaryWindow;
    use city_core::Vec3 as SimVec3;
    use city_scene::{AgentVisual, Posture};
    use std::any::TypeId;

    /// Stehender Bewohner im Freien, Füße bei `foot`, Blick nach Norden.
    fn at(id: u32, foot: [f32; 3]) -> AgentVisual {
        let [x, y, z] = foot;
        AgentVisual {
            agent: AgentId(id),
            position: SimVec3::new(x, y, z),
            ..visual(None, 0, 0.0)
        }
    }

    fn scene(agents: Vec<AgentVisual>) -> Scene {
        Scene {
            agents,
            counters: default(),
            clock: String::new(),
        }
    }

    fn cut(floor: Option<i8>) -> ViewCut {
        ViewCut {
            floor,
            covers: false,
            levels: vec![-1, 0, 1, 2],
        }
    }

    /// Trifft ein waagerechter Strahl aus 5 m Entfernung nach Westen, der durch
    /// `through` geht?
    fn hits(v: &AgentVisual, through: Vec3) -> bool {
        hits_with(v, &default(), through)
    }

    fn hits_with(v: &AgentVisual, figures: &Figures, through: Vec3) -> bool {
        let scene = scene(vec![v.clone()]);
        let from = through + 5.0 * Vec3::X;
        let found = pick(
            from,
            Dir3::NEG_X,
            40.0,
            &scene,
            &cut(None),
            &default(),
            figures,
        );
        found.is_some()
    }

    /// Steht die Figur höher als die Kapsel, zählt, wo man die Figur sieht.
    #[test]
    fn pick_follows_the_raised_figure() {
        let v = at(1, [0.0, 0.0, 0.0]);
        let (over, under) = (Vec3::Y * 2.0, Vec3::Y * 0.2);
        assert!(!hits(&v, over) && hits(&v, under));
        let raised = Figures::only(v.agent, 0.5, Body::upright());
        assert!(hits_with(&v, &raised, over) && !hits_with(&v, &raised, under));
        let other = Figures::only(AgentId(2), 0.5, Body::upright());
        assert!(!hits_with(&v, &other, over) && hits_with(&v, &other, under));
    }

    /// Liegt die Figur, zählt der liegende Körper auf der Höhe des Betts, auch ihr Kopf.
    #[test]
    fn pick_follows_the_lying_figure() {
        let v = at(1, [0.0, 0.0, 0.0]);
        let lying = Body {
            axis: (Vec3::ZERO, 1.7 * Vec3::Z),
            top: 0.85 * Vec3::Z,
        };
        let lying = Figures::only(v.agent, 0.6, lying);
        // Der Blick geht nach Norden, der Kopf liegt also im Süden (+Z).
        for (z, hit) in [(-0.4, false), (0.1, true), (1.7, true), (2.1, false)] {
            assert_eq!(hits_with(&v, &lying, Vec3::new(0.0, 0.6, z)), hit, "{z}");
        }
        assert!(!hits_with(&v, &lying, Vec3::Y * 1.4), "wo sie stünde");
    }

    /// Es zählt die gezeichnete Kapsel, nicht eine stehende.
    #[test]
    fn pick_hits_standing_sitting_lying() {
        let mut v = at(1, [0.0, 0.0, 0.0]);
        let head = Vec3::Y * 1.6;
        assert!(hits(&v, head) && hits(&v, Vec3::Y * 0.1));
        assert!(!hits(&v, Vec3::new(0.0, 1.0, 0.4)), "daneben");
        assert!(!hits(&v, Vec3::Y * 2.0), "darüber");
        v.posture = Posture::Sitting;
        assert!(!hits(&v, head) && hits(&v, Vec3::Y * 1.2));
        // Füße im Norden (−Z), Kopf im Süden.
        v.posture = Posture::Lying { surface: 0.92 };
        assert!(hits(&v, Vec3::new(0.0, 1.2, 0.7)) && hits(&v, Vec3::new(0.0, 1.2, -0.7)));
        assert!(!hits(&v, Vec3::Y * 1.5) && !hits(&v, Vec3::Y * 0.5));
    }

    /// Aus der Ferne reicht knapp daneben, aber wer wirklich im Strahl steht,
    /// geht vor. Hinter der Reichweite und hinter der Kamera ist niemand.
    #[test]
    fn pick_prefers_the_real_hit() {
        let eye = Vec3::new(0.0, 1.0, 0.0);
        let beside = at(1, [60.0, 0.0, 0.5]);
        let exact = at(2, [100.0, 0.0, 0.0]);
        let behind = at(3, [-3.0, 0.0, 0.0]);
        let pick = |agents: &[&AgentVisual], range| {
            let scene = scene(agents.iter().map(|&v| v.clone()).collect());
            pick(
                eye,
                Dir3::X,
                range,
                &scene,
                &cut(None),
                &default(),
                &default(),
            )
            .map(|id| id.0)
        };
        assert_eq!(pick(&[&beside, &behind], CURSOR_RANGE), Some(1));
        assert_eq!(pick(&[&beside, &exact], CURSOR_RANGE), Some(2));
        assert_eq!(pick(&[&beside, &exact], 70.0), Some(1));
        assert_eq!(pick(&[&exact, &behind], 70.0), None);
        // Zwei knapp daneben: der näher am Zeiger, nicht der näher an der Kamera.
        let closer = at(6, [90.0, 0.0, 0.4]);
        assert_eq!(pick(&[&beside, &closer], CURSOR_RANGE), Some(6));
        assert_eq!(pick(&[&beside, &closer], 70.0), Some(1));
        // Zwei Treffer: der nähere. Gleich nah: die kleinere Nummer.
        let nearer = at(4, [90.0, 0.0, 0.0]);
        assert_eq!(pick(&[&exact, &nearer], CURSOR_RANGE), Some(4));
        let same = at(5, [90.0, 0.0, 0.0]);
        assert_eq!(pick(&[&same, &nearer], CURSOR_RANGE), Some(4));
    }

    /// Frei sein muss die Sicht auf den Punkt, auf den man zeigt; knapp daneben die
    /// auf den Bewohner selbst.
    #[test]
    fn pick_looks_at_the_point_that_counts() {
        let eye = Vec3::new(0.0, 1.0, 0.0);
        for (z, wall) in [(0.2, 0.15..0.6), (0.5, -0.3..0.2)] {
            let part = GrayPart {
                building: None,
                floor: 0,
                look: Look::Wall,
            };
            let (min, max) = (
                Vec3::new(58.0, 0.0, wall.start),
                Vec3::new(59.0, 2.0, wall.end),
            );
            let walls = Occluders {
                boxes: vec![(part, min, max)],
                ..default()
            };
            let scene = scene(vec![at(1, [60.0, 0.0, z])]);
            let found = pick(
                eye,
                Dir3::X,
                CURSOR_RANGE,
                &scene,
                &cut(None),
                &walls,
                &default(),
            );
            assert_eq!(found, Some(AgentId(1)), "{z}");
        }
    }

    /// Im Wohnzimmer von Haus A: Von draußen verdeckt ihn die Wand, von oben ist
    /// er zu sehen. Über dem Schnitt ist er so unsichtbar wie seine Kapsel. Steht
    /// jemand davor, fällt die Wahl auf den Sichtbaren.
    #[test]
    fn pick_ignores_hidden_and_walls() {
        let app = drawn_app();
        let walls = app.world().resource::<Occluders>();
        let layout = &app.world().resource::<Content>().layout;
        let room = (layout.places())
            .find(|p| p.floor == 1 && p.name == "Wohnzimmer")
            .unwrap();
        let c = room.rect.center();
        let inside = AgentVisual {
            position: c,
            floor: 1,
            building: room.building.clone(),
            ..at(1, [0.0; 3])
        };
        let chest = Vec3::new(c.x, c.y + 1.0, c.z);
        let street = Vec3::new(c.x, c.y + 1.0, 8.0);
        let above = chest + Vec3::Y * 12.0;
        let pick = |eye: Vec3, agents: &[&AgentVisual], cut: &ViewCut| {
            let scene = scene(agents.iter().map(|&v| v.clone()).collect());
            let dir = Dir3::new(chest - eye).unwrap();
            pick(eye, dir, CURSOR_RANGE, &scene, cut, walls, &default()).map(|id| id.0)
        };
        let shown = cut(Some(1));
        assert_eq!(pick(street, &[&inside], &shown), None, "durch die Wand");
        assert_eq!(pick(above, &[&inside], &shown), Some(1));
        assert_eq!(pick(above, &[&inside], &cut(Some(0))), None, "Schnitt");
        assert_eq!(pick(above, &[&inside], &cut(None)), None, "Boden darüber");
        let far = AgentVisual {
            agent: AgentId(2),
            position: SimVec3::new(c.x, c.y, c.z - 30.0),
            building: None,
            ..inside.clone()
        };
        assert_eq!(pick(street, &[&inside, &far], &shown), None);
        let front = AgentVisual {
            position: SimVec3::new(c.x, c.y, 4.0),
            ..far
        };
        assert_eq!(pick(street, &[&inside, &front], &shown), Some(2));
    }

    pub(crate) fn inspected(app: &App) -> (Option<u32>, bool) {
        let i = app.world().resource::<Inspected>();
        (i.agent.map(|id| id.0), i.hit)
    }

    /// Das Viertel mit Feld. Der Takt steht, damit niemand wegläuft.
    pub(crate) fn field_app(captures: bool, cursor: bool) -> App {
        let mut app = drawn_app();
        // Die App ist schon fertig gebaut und nimmt keine Plugins mehr an.
        InspectPlugin(InspectRules { captures, cursor }).build(&mut app);
        app.init_asset::<GizmoAsset>();
        PathPlugin.build(&mut app);
        app.world_mut().run_system_cached(spawn).unwrap();
        app.world_mut().resource_mut::<Clockwork>().paused = true;
        app.world_mut().resource_mut::<Follow>().agent = None;
        app.update();
        app
    }

    /// Text des Felds, wenn es zu sehen ist.
    fn field(app: &mut App) -> Option<String> {
        let mut fields =
            (app.world_mut()).query_filtered::<(&Text, &Visibility), With<AgentField>>();
        let (text, vis) = fields.single(app.world()).unwrap();
        (*vis != Visibility::Hidden).then(|| text.0.clone())
    }

    /// Fenster, dessen Zeiger in der Bildmitte steht, und eine Kamera, die wie im
    /// Spiel rechnet.
    pub(crate) fn point_at_centre(app: &mut App) {
        let mut window = Window {
            resolution: (1280, 720).into(),
            ..default()
        };
        window.set_cursor_position(Some(Vec2::new(640.0, 360.0)));
        app.world_mut().spawn((window, PrimaryWindow));
        let mut cams = app.world_mut().query::<(&mut Camera, &Projection)>();
        let (mut cam, projection) = cams.single_mut(app.world_mut()).unwrap();
        cam.computed.clip_from_view = projection.get_clip_from_view();
        cam.computed.target_info = Some(RenderTargetInfo {
            physical_size: UVec2::new(1280, 720),
            scale_factor: 1.0,
        });
    }

    /// Stellt die Kamera 6 m schräg über den ersten sichtbaren Bewohner.
    fn look_at_someone(app: &mut App) -> u32 {
        app.world_mut().resource_mut::<ViewCut>().floor = None;
        let scene = app.world().resource::<CurrentScene>();
        let v = scene.0.agents[0].clone();
        let (a, b) = capsule_axis(&v);
        let target = (a + b) / 2.0;
        app.world_mut().resource_mut::<ViewCut>().floor = Some(v.floor);
        let p = CamPoint::looking(target + Vec3::new(0.3, 6.0, 0.0), target);
        let mut cams = app.world_mut().query::<(&mut Transform, &mut FlyCam)>();
        for (mut tf, mut cam) in cams.iter_mut(app.world_mut()) {
            (*tf, *cam) = (p.transform(), FlyCam::new(&p));
        }
        v.agent.0
    }

    /// Im Beobachter gilt der Mauszeiger, sonst der Verfolgte; `L` verbirgt das
    /// Feld. In der Messung zählt der Zeiger nicht.
    #[test]
    fn cursor_then_followed_then_nobody() {
        for cursor in [true, false] {
            let mut app = field_app(false, cursor);
            assert_eq!((inspected(&app), field(&mut app)), ((None, false), None));
            let id = look_at_someone(&mut app);
            app.update();
            assert_eq!(inspected(&app), (None, false), "ohne Zeiger");
            point_at_centre(&mut app);
            app.update();
            let want = cursor.then_some(id);
            assert_eq!(inspected(&app), (want, cursor));
            assert_eq!(field(&mut app).is_some(), cursor);
            if let Some(text) = field(&mut app) {
                assert!(text.contains(" · LOD "), "{text}");
                app.world_mut().resource_mut::<Labels>().on = false;
                app.update();
                assert_eq!(field(&mut app), None);
                assert_eq!(inspected(&app), (want, true), "nur das Feld ist aus");
            }
        }
        let mut app = field_app(false, true);
        let someone = app.world().resource::<CurrentScene>().0.agents[2].agent;
        app.world_mut().resource_mut::<Follow>().agent = Some(someone);
        app.update();
        assert_eq!(inspected(&app), (Some(someone.0), false));
        assert!(field(&mut app).is_some());
        // Gibt es ihn nicht mehr, ist das Feld leer und die Kamera steht.
        let mut sim = app.world_mut().resource_mut::<Sim>();
        assert!(sim.0.despawn_agent(someone));
        app.world_mut().resource_mut::<Clockwork>().paused = false;
        for _ in 0..10 {
            app.update();
        }
        assert_eq!(field(&mut app), None);
    }

    /// Nach `F` steht der Verfolgte in der Bildmitte, unter dem Zeiger. Solange der
    /// ruht, zählt er nicht, und `F` beendet das Folgen, wer auch immer dort
    /// vorbeikommt. Bewegt er sich, gilt er wieder eine Weile.
    #[test]
    fn resting_cursor_does_not_count_while_following() {
        let mut app = field_app(false, true);
        let id = look_at_someone(&mut app);
        point_at_centre(&mut app);
        app.update();
        let followed = |app: &App| app.world().resource::<Follow>().agent.map(|id| id.0);
        tap(&mut app, KeyCode::KeyF);
        assert_eq!(
            (followed(&app), inspected(&app)),
            (Some(id), (Some(id), false))
        );
        tap(&mut app, KeyCode::KeyF);
        // Ohne Folgen zählt auch der ruhende Zeiger.
        assert_eq!((followed(&app), inspected(&app)), (None, (Some(id), true)));

        tap(&mut app, KeyCode::KeyF);
        assert_eq!(inspected(&app), (Some(id), false));
        let mut windows = app.world_mut().query::<&mut Window>();
        let mut window = windows.single_mut(app.world_mut()).unwrap();
        window.set_cursor_position(Some(Vec2::new(641.0, 361.0)));
        for _ in 0..3 {
            app.update();
            assert_eq!(inspected(&app), (Some(id), true));
        }
    }

    /// Einmal bewegt und liegen gelassen: Kurz gilt noch der Fremde unter dem
    /// Zeiger, danach wieder der Verfolgte, und `F` beendet das Folgen.
    #[test]
    fn moved_cursor_comes_to_rest_again() {
        let mut app = field_app(false, true);
        point_at_centre(&mut app);
        let people = app.world().resource::<CurrentScene>().0.agents.clone();
        // Zwei, die im selben Bild zu sehen sind; der Zeiger liegt auf dem zweiten.
        let mut pairs = people
            .iter()
            .flat_map(|v| people.iter().map(move |o| (v.agent, o)))
            .filter(|(followed, other)| *followed != other.agent);
        let (id, stranger) = pairs
            .find_map(|(followed, other)| {
                app.insert_resource(Follow {
                    agent: Some(followed),
                    offset: crate::camera::FOLLOW_OFFSET,
                    auto_floor: true,
                });
                app.update();
                let mut cams = app.world_mut().query::<(&Camera, &Transform)>();
                let (camera, tf) = cams.single(app.world()).unwrap();
                let (a, b) = capsule_axis(other);
                let at = camera.world_to_viewport(&GlobalTransform::from(*tf), (a + b) / 2.0);
                let mut windows = app.world_mut().query::<&mut Window>();
                let mut window = windows.single_mut(app.world_mut()).unwrap();
                window.set_cursor_position(at.ok());
                app.update();
                let ids = (followed.0, other.agent.0);
                (inspected(&app) == (Some(ids.1), true)).then_some(ids)
            })
            .expect("zwei in einem Bild");
        crate::player::tests::frames(&mut app, 60);
        assert_eq!(inspected(&app), (Some(stranger), true), "nach 1 s");
        crate::player::tests::frames(&mut app, 65);
        assert_eq!(inspected(&app), (Some(id), false), "nach gut 2 s");
        tap(&mut app, KeyCode::KeyF);
        assert_eq!(app.world().resource::<Follow>().agent, None);
    }

    /// In First-Person gilt die Bildmitte, der Zeiger nicht.
    #[test]
    fn centre_counts_in_first_person() {
        let mut app = field_app(false, false);
        app.world_mut().resource_mut::<Clockwork>().paused = false;
        let v = app.world().resource::<CurrentScene>().0.agents[0].clone();
        // Zwei Schritte südlich von ihm, Blick nach Norden auf die Brust.
        let foot = Vec3::new(v.position.x, v.position.y, v.position.z);
        app.insert_resource(Player::at(foot + Vec3::Z * 0.8, 0.0));
        tap(&mut app, KeyCode::Tab);
        app.world_mut().resource_mut::<Clockwork>().paused = true;
        let (a, b) = capsule_axis(&v);
        let eye = foot + Vec3::new(0.0, crate::player::EYE_HEIGHT, 0.8);
        let look = CamPoint::looking(eye, (a + b) / 2.0);
        let mut player = app.world_mut().resource_mut::<Player>();
        (player.yaw, player.pitch) = (look.yaw_deg, look.pitch_deg);
        app.update();
        assert_eq!(inspected(&app), (Some(v.agent.0), true));

        // So weit wie die Namen, auch ohne Wände dazwischen.
        *app.world_mut().resource_mut::<Occluders>() = default();
        for (away, seen) in [(38.0, true), (42.0, false)] {
            let mut player = app.world_mut().resource_mut::<Player>();
            *player = Player::at(foot + Vec3::Z * away, 0.0);
            let eye = foot + Vec3::new(0.0, crate::player::EYE_HEIGHT, away);
            let look = CamPoint::looking(eye, (a + b) / 2.0);
            (player.yaw, player.pitch) = (look.yaw_deg, look.pitch_deg);
            app.update();
            let want = (seen.then_some(v.agent.0), seen);
            assert_eq!(inspected(&app), want, "{away} m");
        }
    }

    /// Sobald jemand mit einem Weg gewählt ist, erscheint die Linie, mit `L`
    /// verschwindet sie. Am Anfang wird unsichtbar gezeichnet, in Aufnahmen nie:
    /// Dort käme sonst eine Zeichnung ins Bild, die es ohne `--info` nicht gibt.
    #[test]
    fn line_warms_up_and_follows_the_selection() {
        for held in [false, true] {
            let mut app = field_app(true, true);
            app.world_mut().resource_mut::<Clockwork>().held = held;
            // Farben der Linien im Bild.
            let colors = |app: &mut App| {
                app.update();
                let handles = app.world().resource::<GizmoHandles>().handles();
                let handle = handles[&TypeId::of::<InspectGizmos>()].as_ref()?;
                let lines = app.world().resource::<Assets<GizmoAsset>>().get(handle);
                Some(lines.unwrap().buffer().strip_colors.clone())
            };
            let drawn = |app: &mut App| colors(app).is_some();
            // Den ersten Frame hatte die App schon.
            for _ in 1..WARM_UP_FRAMES {
                assert_eq!(drawn(&mut app), !held);
            }
            assert!(!drawn(&mut app), "niemand gewählt");
            // Um 04:52 ist der Bäcker unterwegs.
            let mut sim = app.world_mut().resource_mut::<Sim>();
            sim.0.run_until(city_core::SimTime::at(1, 4, 52), true);
            let baker = crate::camera::find_agent(&sim.0, "Peter_Schwarz");
            app.world_mut().resource_mut::<Follow>().agent = baker;
            // Die laufende Kante kräftig, die danach blass.
            let colors = colors(&mut app).unwrap();
            assert!(colors.contains(&WALKED.into()) && colors.contains(&PLANNED.into()));
            // Zu Fuß sieht man sie nicht.
            if !held {
                app.insert_resource(ViewMode::FirstPerson);
                assert!(!drawn(&mut app));
                app.insert_resource(ViewMode::Observer);
                assert!(drawn(&mut app));
            }
            app.world_mut().resource_mut::<Labels>().on = false;
            assert!(!drawn(&mut app));
        }
    }

    /// Aufnahmen: ohne `--info` niemand, mit `--info` der Verfolgte. Bei einem
    /// Bild vom Spieler (`fp:`) gilt die Bildmitte.
    #[test]
    fn captures_show_the_field_only_on_request() {
        for info in [false, true] {
            let mut app = field_app(info, true);
            app.world_mut().resource_mut::<Clockwork>().held = true;
            point_at_centre(&mut app);
            let id = look_at_someone(&mut app);
            app.update();
            assert_eq!(inspected(&app), (None, false), "die Maus zählt nicht");
            app.world_mut().resource_mut::<Doors>().viewer = Some(Vec3::ZERO);
            app.update();
            assert_eq!(inspected(&app), (info.then_some(id), info));
            assert_eq!(field(&mut app).is_some(), info);
        }
    }

    /// Mit Spieler fehlen LOD und IDs, bis die Werte offen sind, und unter der offenen Tasche
    /// fehlt das Feld zu Fuß ganz.
    #[test]
    fn im_spiel_ohne_entwicklerzeilen() {
        let mut app = field_app(false, true);
        app.init_resource::<Panels>();
        let id = crate::camera::find_agent(&app.world().resource::<Sim>().0, "Peter_Schwarz");
        app.world_mut().resource_mut::<Follow>().agent = id;
        app.update();
        assert!(field(&mut app).unwrap().contains("LOD"));
        app.init_resource::<Doing>();
        app.update();
        let plain = field(&mut app).unwrap();
        assert!(plain.starts_with("Peter Schwarz · Bäcker"), "{plain}");
        assert!(!plain.contains("LOD") && !plain.contains('('), "{plain}");
        app.world_mut().resource_mut::<Panels>().values = true;
        app.update();
        assert!(field(&mut app).unwrap().contains("LOD"));

        let mut bag = Bag::default();
        bag.open = true;
        app.insert_resource(bag);
        app.update();
        assert!(
            field(&mut app).is_some(),
            "im Beobachter gibt es keine Tasche"
        );
        app.insert_resource(ViewMode::FirstPerson);
        app.update();
        assert!(field(&mut app).is_none());
    }
}
