//! Overlay und Beschriftungen als Bevy-UI (Aufgabe 3.3, Entwurf M3 §1.6,
//! E8; kein egui im Spiel).
//!
//! - Die UI-Wurzel trägt `UiTargetCamera` der Beobachterkamera. So landet
//!   sie auch im Aufnahme-Bild, das die Kamera ohne Fenster in ein `Image`
//!   rendert.
//! - Oben links das Overlay: Wochentag und Uhrzeit, Zeitfaktor (mit `--x1`
//!   bei 1× auch Verhältnis und Gehtempo), Schnitt,
//!   Zähler, Tick und die Zahl der Bewohner in LOD 0 (wenn es welche gibt).
//!   Darunter, nur mit Fenster, die Bildrate ([`RecentFps`]) und die Festhänger.
//!   Den Wortlaut gibt `city_scene::overlay_lines` vor.
//! - Über jeder Kapsel „Vorname · Tätigkeit“, nur auf gezeigten Stockwerken
//!   und bis [`LABEL_RANGE`] Abstand zur Kamera; Taste `L` schaltet sie aus
//!   und ein. Nähere Beschriftungen liegen über ferneren. Dieselbe Taste
//!   schaltet die Möbel-Beschriftungen (`furniture`, ab 3.1b).
//! - Schrift: Hack aus `epaint_default_fonts` (MIT/Bitstream Vera, steht
//!   schon im Lockfile). Bevys eingebaute Schrift hat nur ASCII; Umlaute,
//!   „·“, „→“ und „—“ fehlen ihr.

use bevy::prelude::*;
use city_core::{SimTime, TimeScale};
use city_nav::WALK_TICKS_PER_METER;
use city_scene::{OverlayData, overlay_lines, stuck_text};

use crate::agents::{Capsules, capsule_shown, capsule_top};
use crate::bridge::{Clockwork, Content, CurrentScene, Sim, scale_text};
use crate::camera::FlyCam;
use crate::frames::FrameTimes;
use crate::graybox::{Occluders, ViewCut};
use crate::player::ViewMode;

/// Beschriftungen nur bis zu diesem Abstand zur Kamera (Meter). Der Entwurf
/// nennt 30 m; die Kamerapunkte „Haus A“ und „Bäckerei“ liegen 30–35 m vor
/// den Räumen.
pub const LABEL_RANGE: f32 = 40.0;

/// Schriftgröße der Beschriftungen und des Overlays (logische Pixel).
pub const LABEL_SIZE: f32 = 13.0;

/// Hilfezeile am unteren Rand (nur im Fenster, nicht in Aufnahmen) je
/// Ansicht. Sie muss in einer Zeile in das Standardfenster von 1280 px passen;
/// die Prüftasten `N` und `G` stehen deshalb nur in `docs/compat.md`.
pub const fn help_line(mode: ViewMode) -> &'static str {
    match mode {
        ViewMode::Observer => {
            "Tab zu Fuß · 1–5 Zeit · Leertaste Pause · T Licht · L Namen · F folgen · F1–F6 Kamera · \
             Bild↑/↓ Stock · C Decken · M Möbel · WASD/QE Flug, Pfeile Blick"
        }
        ViewMode::FirstPerson => {
            "Tab Beobachter · WASD gehen · Umschalt rennen · Maus/Pfeile umsehen · Esc/Klick Maus · \
             1–5 Zeit · Leertaste Pause · T Licht · L Namen · K Sperren"
        }
    }
}

/// Hinweis in First-Person, solange der Spieler nicht gehen kann.
pub fn walk_hint(mode: ViewMode, clock: &Clockwork) -> Option<&'static str> {
    if mode == ViewMode::Observer {
        None
    } else if clock.paused {
        Some("Pause – Leertaste")
    } else if clock.scale != TimeScale::X1 {
        Some("Zeitraffer – WASD geht wieder bei 1×")
    } else {
        None
    }
}
const OVERLAY_SIZE: f32 = 16.0;

/// Hintergrund der Texte: dunkel und halbtransparent, denn Himmel und
/// Wände sind hell.
pub const TEXT_BACKGROUND: Color = Color::srgba(0.05, 0.05, 0.08, 0.62);

/// UI-Wurzel (an der Beobachterkamera).
#[derive(Resource, Clone, Copy, Debug)]
pub struct HudRoot(pub Entity);

/// Schrift und Schalter der Beschriftungen.
#[derive(Resource, Clone, Debug)]
pub struct Labels {
    pub on: bool,
    pub font: Handle<Font>,
}

/// Beschriftung einer Kapsel.
#[derive(Component)]
pub struct AgentLabel;

#[derive(Component)]
struct OverlayText;

#[derive(Component)]
struct HelpText;

#[derive(Component)]
struct HintText;

/// Über so viele Sekunden mittelt das Overlay die Bildrate.
const FPS_WINDOW: f64 = 10.0;
/// So oft rechnet es sie neu (Sekunden), sonst wäre sie nicht zu lesen.
const FPS_EVERY: f32 = 0.5;

/// Bildrate der letzten Sekunden für das Overlay.
#[derive(Resource)]
struct RecentFps {
    times: FrameTimes,
    /// Sekunden seit der letzten Rechnung.
    age: f32,
    /// Mittel und 1-%-Tief.
    shown: Option<(f32, f32)>,
}

impl Default for RecentFps {
    fn default() -> Self {
        Self {
            times: FrameTimes::recent(FPS_WINDOW),
            age: 0.0,
            shown: None,
        }
    }
}

impl RecentFps {
    /// Zählt ein Bild, `seconds` nach dem davor.
    fn frame(&mut self, seconds: f32) {
        if seconds <= 0.0 {
            return;
        }
        self.times.push(1_000.0 * seconds);
        self.age += seconds;
        if self.age >= FPS_EVERY {
            self.age = 0.0;
            self.shown = self.times.stats().map(|s| (s.mean_fps, s.low1_fps));
        }
    }
}

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RecentFps>()
            .init_resource::<AgentLabelRects>()
            .add_systems(
                Update,
                (
                    label_keys,
                    update_help.after(crate::bridge::BridgeSet::Tick),
                    place_labels.after(crate::graybox::apply_cut),
                    update_overlay
                        .after(crate::bridge::BridgeSet::Scene)
                        .after(crate::graybox::apply_cut),
                ),
            );
    }
}

/// Startup (nach dem Anlegen der Kamera): Schrift, UI-Wurzel, Overlay.
pub fn spawn(
    mut commands: Commands,
    mut fonts: ResMut<Assets<Font>>,
    cams: Query<Entity, With<FlyCam>>,
    clock: Res<Clockwork>,
    mode: Res<ViewMode>,
) {
    let font = fonts.add(Font::from_bytes(
        epaint_default_fonts::HACK_REGULAR.to_vec(),
    ));
    let cam = cams.single().expect("genau eine Beobachterkamera");
    let root = commands
        .spawn((
            Node {
                width: percent(100),
                height: percent(100),
                position_type: PositionType::Absolute,
                ..default()
            },
            UiTargetCamera(cam),
        ))
        .id();
    commands.spawn((
        OverlayText,
        Text::new(""),
        TextFont {
            font: font.clone().into(),
            font_size: FontSize::Px(OVERLAY_SIZE),
            ..default()
        },
        TextColor(Color::WHITE),
        Node {
            position_type: PositionType::Absolute,
            left: px(8),
            top: px(8),
            padding: UiRect::axes(px(8), px(4)),
            ..default()
        },
        BackgroundColor(TEXT_BACKGROUND),
        GlobalZIndex(10),
        ChildOf(root),
    ));
    if !clock.held {
        commands.spawn((
            HelpText,
            Text::new(help_line(*mode)),
            TextFont {
                font: font.clone().into(),
                font_size: FontSize::Px(LABEL_SIZE),
                ..default()
            },
            TextColor(Color::srgb(0.9, 0.9, 0.9)),
            Node {
                position_type: PositionType::Absolute,
                left: px(8),
                bottom: px(8),
                padding: UiRect::axes(px(6), px(3)),
                ..default()
            },
            BackgroundColor(TEXT_BACKGROUND),
            GlobalZIndex(10),
            ChildOf(root),
        ));
    }
    if !clock.held {
        // Mittig im unteren Drittel, über der ganzen Breite zentriert.
        commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100),
                    bottom: percent(25),
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                ChildOf(root),
            ))
            .with_child((
                HintText,
                Text::new(""),
                TextFont {
                    font: font.clone().into(),
                    font_size: FontSize::Px(OVERLAY_SIZE),
                    ..default()
                },
                TextColor(Color::WHITE),
                Node {
                    padding: UiRect::axes(px(8), px(4)),
                    ..default()
                },
                BackgroundColor(TEXT_BACKGROUND),
                Visibility::Hidden,
            ));
    }
    commands.insert_resource(HudRoot(root));
    commands.insert_resource(Labels { on: true, font });
}

/// Hilfezeile und Hinweis nach Ansicht und Takt.
fn update_help(
    mode: Res<ViewMode>,
    clock: Res<Clockwork>,
    mut help: Query<&mut Text, (With<HelpText>, Without<HintText>)>,
    mut hint: Query<(&mut Text, &mut Visibility), With<HintText>>,
) {
    if mode.is_changed() {
        for mut text in &mut help {
            help_line(*mode).clone_into(&mut text.0);
        }
    }
    let now = walk_hint(*mode, &clock);
    for (mut text, mut vis) in &mut hint {
        if let Some(now) = now {
            if text.0 != now {
                now.clone_into(&mut text.0);
            }
            vis.set_if_neq(Visibility::Inherited);
        } else {
            vis.set_if_neq(Visibility::Hidden);
        }
    }
}

/// Neuer, noch leerer Beschriftungs-Knoten einer Kapsel unter der Wurzel.
pub fn spawn_label(
    commands: &mut Commands,
    root: &HudRoot,
    labels: &Labels,
    agent: city_core::AgentId,
) -> Entity {
    let e = spawn_text_label(
        commands,
        root,
        labels,
        format!("Beschriftung {agent}"),
        String::new(),
        Color::WHITE,
    );
    commands.entity(e).insert(AgentLabel);
    e
}

/// Verborgener Beschriftungs-Knoten mit festem Text unter der Wurzel, im
/// Stil der Kapsel-Beschriftungen (auch für Möbel).
pub fn spawn_text_label(
    commands: &mut Commands,
    root: &HudRoot,
    labels: &Labels,
    name: String,
    text: String,
    color: Color,
) -> Entity {
    commands
        .spawn((
            Name::new(name),
            Text::new(text),
            TextFont {
                font: labels.font.clone().into(),
                font_size: FontSize::Px(LABEL_SIZE),
                ..default()
            },
            TextColor(color),
            TextLayout::no_wrap(),
            Node {
                position_type: PositionType::Absolute,
                padding: UiRect::axes(px(4), px(1)),
                ..default()
            },
            BackgroundColor(TEXT_BACKGROUND),
            Visibility::Hidden,
            ChildOf(root.0),
        ))
        .id()
}

fn label_keys(keys: Option<Res<ButtonInput<KeyCode>>>, mut labels: ResMut<Labels>) {
    if keys.is_some_and(|k| k.just_pressed(KeyCode::KeyL)) {
        labels.on = !labels.on;
    }
}

/// Setzt Text und Bildposition jeder Beschriftung (über dem Kopf, mittig).
///
/// Gezeigt wird eine Beschriftung nur, wenn ihre Kapsel auf einem gezeigten
/// Stockwerk steht, höchstens [`LABEL_RANGE`] entfernt ist und zwischen
/// Kamera und Kopf keine gezeigte Box der Graubox liegt. Überlappt sie eine
/// nähere, rückt sie nach oben.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
/// Bildrechtecke der Bewohner-Beschriftungen dieses Frames; die
/// Möbel-Beschriftungen weichen ihnen aus.
#[derive(Resource, Clone, Debug, Default)]
pub struct AgentLabelRects(pub Vec<Rect>);

#[allow(clippy::too_many_arguments)]
pub fn place_labels(
    scene: Res<CurrentScene>,
    capsules: Res<Capsules>,
    labels: Res<Labels>,
    cut: Res<ViewCut>,
    occluders: Res<Occluders>,
    mut rects: ResMut<AgentLabelRects>,
    cams: Query<(&Camera, &Transform), With<FlyCam>>,
    mut nodes: Query<
        (
            &mut Node,
            &mut Text,
            &mut Visibility,
            &mut ZIndex,
            &ComputedNode,
        ),
        With<AgentLabel>,
    >,
) {
    let Ok((camera, cam_tf)) = cams.single() else {
        return;
    };
    // Die Kamera hat sich in diesem Frame vielleicht bewegt; ihr
    // `GlobalTransform` folgt erst in `PostUpdate`.
    let cam_global = GlobalTransform::from(*cam_tf);
    let eye = cam_tf.translation;
    let viewport = camera.logical_viewport_size().unwrap_or(Vec2::ZERO);

    // Kandidaten mit Abstand, nächste zuerst (bei Gleichstand nach AgentId).
    let mut candidates = Vec::new();
    for v in &scene.0.agents {
        let Some(e) = capsules.0.get(&v.agent) else {
            continue;
        };
        let foot = Vec3::new(v.position.x, v.position.y, v.position.z);
        let head = foot + Vec3::Y * (capsule_top(v) - 0.2);
        let anchor = foot + Vec3::Y * (capsule_top(v) + 0.25);
        let distance = anchor.distance(eye);
        if !labels.on || !capsule_shown(&cut, v) || distance > LABEL_RANGE {
            continue;
        }
        let Some(p) = camera
            .world_to_viewport(&cam_global, anchor)
            .ok()
            .filter(|p| p.x >= 0.0 && p.y >= 0.0 && p.x <= viewport.x && p.y <= viewport.y)
        else {
            continue;
        };
        if occluders.blocks(&cut, eye, head) {
            continue;
        }
        candidates.push((distance, v, e.label, p));
    }
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.agent.cmp(&b.1.agent)));

    let mut shown = std::collections::BTreeSet::new();
    let mut placed: Vec<Rect> = Vec::new();
    for (distance, v, label, p) in candidates {
        let Ok((mut node, mut text, mut vis, mut z, computed)) = nodes.get_mut(label) else {
            continue;
        };
        shown.insert(v.agent);
        if text.0 != v.label {
            text.0.clone_from(&v.label);
        }
        let size = computed.size() * computed.inverse_scale_factor();
        let mut rect = Rect::from_corners(
            Vec2::new(p.x - size.x / 2.0, p.y - size.y),
            Vec2::new(p.x + size.x / 2.0, p.y),
        );
        for _ in 0..6 {
            if !placed.iter().any(|r| !r.intersect(rect).is_empty()) {
                break;
            }
            rect.min.y -= size.y + 1.0;
            rect.max.y -= size.y + 1.0;
        }
        if size.x > 0.0 {
            placed.push(rect);
        }
        node.left = px(rect.min.x);
        node.top = px(rect.min.y);
        // Nähere Beschriftungen oben.
        z.set_if_neq(ZIndex(-(distance * 10.0) as i32));
        vis.set_if_neq(Visibility::Inherited);
    }
    for (agent, e) in &capsules.0 {
        if !shown.contains(agent)
            && let Ok((_, _, mut vis, _, _)) = nodes.get_mut(e.label)
        {
            vis.set_if_neq(Visibility::Hidden);
        }
    }
    rects.0 = placed;
}

/// Die Stufe 1× beim Vergleich: Zeitfaktor und Gehtempo, „1× = 1:10, 1,25 m/s“.
pub fn x1_text(x1: u32) -> String {
    let ratio = u64::from(x1) / SimTime::TICKS_PER_SECOND;
    let speed = f64::from(x1) / WALK_TICKS_PER_METER;
    format!("1× = 1:{ratio}, {speed} m/s").replace('.', ",")
}

/// Text des Overlays: eine Zeile, mit Bildrate oder Festhängern zwei. In
/// Aufnahmen steht nur die erste: Die Bildrate hängt dort an Lavapipe, und die
/// Bilder einer Serie bleiben vergleichbar.
pub fn overlay_text(
    scene: &CurrentScene,
    clock: &Clockwork,
    cut: &ViewCut,
    tick: u64,
    fps: Option<(f32, f32)>,
    stuck: Option<&str>,
) -> String {
    let scale = if clock.compare_x1 && clock.scale == TimeScale::X1 {
        x1_text(clock.x1)
    } else {
        scale_text(clock.scale).to_owned()
    };
    let speed = if clock.held {
        "Aufnahme".to_owned()
    } else if clock.paused {
        format!("Pause ({scale})")
    } else {
        scale
    };
    // In Aufnahmen mit Sekunden: Bilder derselben Minute unterscheiden sich.
    let time = if clock.held {
        city_scene::clock_text_seconds(SimTime::from_ticks(tick))
    } else {
        scene.0.clock.clone()
    };
    let [first, second] = overlay_lines(&OverlayData {
        clock: &time,
        speed: &speed,
        cut: &cut.label(),
        counters: scene.0.counters,
        tick,
        fps: fps.filter(|_| !clock.held),
        stuck: stuck.filter(|_| !clock.held),
    });
    if second.is_empty() {
        first
    } else {
        format!("{first}\n{second}")
    }
}

fn update_overlay(
    time: Res<Time<Real>>,
    scene: Res<CurrentScene>,
    clock: Res<Clockwork>,
    cut: Res<ViewCut>,
    (sim, content): (Res<Sim>, Res<Content>),
    mut fps: ResMut<RecentFps>,
    mut overlay: Query<&mut Text, With<OverlayText>>,
) {
    fps.frame(time.delta_secs());
    let stuck = stuck_text(&sim.0.nav_stats(), &sim.0, &content.layout);
    let tick = sim.0.now().ticks();
    let text = overlay_text(&scene, &clock, &cut, tick, fps.shown, stuck.as_deref());
    for mut t in &mut overlay {
        if t.0 != text {
            t.0.clone_from(&text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use city_nav::{
        AgentShape, NavBackend, NavBuildInput, NavError, NavMeshData, NavPath, NavSettings, TileId,
    };
    use city_nav_grid::GridBackend;
    use city_scene::{Scene, SceneCounters};

    /// Hack ist dicktengleich (Vorschub 0,602 em): Beide Hilfezeilen passen mit
    /// Rand und Innenabstand in eine Zeile des 1280 px breiten Fensters.
    #[test]
    fn help_line_fits_the_default_window() {
        for mode in [ViewMode::Observer, ViewMode::FirstPerson] {
            let chars = help_line(mode).chars().count() as f32;
            let width = chars * 0.602 * LABEL_SIZE + 8.0 + 2.0 * 8.0;
            assert!(width <= 1280.0, "{mode:?}: {chars} Zeichen, {width} px");
            // Das Spiel beginnt im Dunkeln: Das Arbeitslicht muss dabeistehen.
            assert!(help_line(mode).contains(" T Licht "), "{mode:?}");
        }
        // `F` folgt nur im Beobachter.
        assert!(help_line(ViewMode::Observer).contains(" F folgen "));
        assert!(!help_line(ViewMode::FirstPerson).contains("folgen"));
    }

    #[test]
    fn hint_tells_why_the_player_stands() {
        let mut clock = Clockwork::new(TimeScale::X20);
        assert_eq!(walk_hint(ViewMode::Observer, &clock), None);
        let hint = walk_hint(ViewMode::FirstPerson, &clock);
        assert!(hint.unwrap().starts_with("Zeitraffer"));
        clock.paused = true;
        let hint = walk_hint(ViewMode::FirstPerson, &clock);
        assert!(hint.unwrap().starts_with("Pause"));
        clock = Clockwork::new(TimeScale::X1);
        assert_eq!(walk_hint(ViewMode::FirstPerson, &clock), None);
    }

    /// Platz einer Overlay-Zeile im Fenster von 1280 px, wie bei der Hilfe.
    fn assert_fits(line: &str) {
        let width = line.chars().count() as f32 * 0.602 * OVERLAY_SIZE + 8.0 + 2.0 * 8.0;
        assert!(width <= 1280.0, "{line}: {width} px");
    }

    fn scene(counters: SceneCounters, clock: &str) -> CurrentScene {
        CurrentScene(Scene {
            agents: Vec::new(),
            counters,
            clock: clock.into(),
        })
    }

    #[test]
    fn overlay_shows_clock_scale_and_counters() {
        let counters = SceneCounters {
            visible: 23,
            travelling: 3,
            outside: 7,
            full: 5,
        };
        let scene = scene(counters, "Di 04:52");
        let cut = ViewCut {
            floor: Some(2),
            covers: false,
            levels: vec![0, 1, 2],
        };
        let mut clock = Clockwork::new(TimeScale::X5);
        let fps = Some((143.4, 96.7));
        assert_eq!(
            overlay_text(&scene, &clock, &cut, 432_610, fps, None),
            "Di 04:52 · 5× · bis 2. OG · sichtbar 23 · unterwegs 3 · Außenwelt 7 · \
             Tick 432 610 · LOD 0: 5\nFPS 143, 1-%-Tief 97 (10 s)"
        );
        clock.paused = true;
        let text = overlay_text(&scene, &clock, &cut, 1, None, None);
        assert!(text.contains("Pause (5×)") && !text.contains('\n'));
        // Aufnahmen haben eine Zeile, so breit und hoch wie immer.
        clock.held = true;
        let tick = SimTime::at(1, 4, 47).ticks() + 11;
        assert_eq!(
            overlay_text(&scene, &clock, &cut, tick, fps, Some("Festhänger 2")),
            "Di 04:47:05 · Aufnahme · bis 2. OG · sichtbar 23 · unterwegs 3 · Außenwelt 7 · \
             Tick 207 251 · LOD 0: 5"
        );
    }

    /// Mittel und 1-%-Tief stehen für die letzten zehn Sekunden da und wechseln
    /// nur zweimal je Sekunde.
    #[test]
    fn fps_change_twice_a_second() {
        let mut fps = RecentFps::default();
        fps.frame(0.0);
        for i in 1..=600 {
            fps.frame(0.01);
            assert_eq!(fps.shown.is_some(), i > 50, "{i}");
        }
        let mut changes = 0;
        for _ in 0..100 {
            let before = fps.shown;
            fps.frame(0.02);
            changes += u32::from(fps.shown != before);
        }
        assert!((3..=4).contains(&changes), "{changes}");
        let (mean, low) = fps.shown.unwrap();
        assert!(mean > 80.0 && mean < 95.0 && (low - 50.0).abs() < 0.1);
        // Zehn Sekunden später ist die schnelle Zeit vergessen.
        for _ in 0..550 {
            fps.frame(0.02);
        }
        assert!((fps.shown.unwrap().0 - 50.0).abs() < 0.1);
    }

    /// Findet nirgends einen Weg.
    struct NoWay;

    impl NavBackend for NoWay {
        fn build(
            &self,
            input: &NavBuildInput,
            settings: &NavSettings,
        ) -> Result<NavMeshData, NavError> {
            GridBackend.build(input, settings)
        }
        fn rebuild_tile(
            &self,
            _: &mut NavMeshData,
            _: TileId,
            _: &NavBuildInput,
        ) -> Result<(), NavError> {
            unreachable!("die Möbel bleiben stehen")
        }
        fn find_path(
            &self,
            _: &NavMeshData,
            _: city_core::Vec3,
            _: city_core::Vec3,
            _: &AgentShape,
        ) -> Option<NavPath> {
            None
        }
        fn nearest_walkable(
            &self,
            mesh: &NavMeshData,
            point: city_core::Vec3,
        ) -> Option<city_core::Vec3> {
            GridBackend.nearest_walkable(mesh, point)
        }
    }

    /// Die Bilder der App und die Festhänger ihrer Simulation kommen im Overlay an.
    #[test]
    fn overlay_gets_frames_and_stuck_walkers() {
        let mut app = crate::doors::tests::drawn_app();
        app.init_resource::<RecentFps>()
            .add_systems(Update, update_overlay);
        app.world_mut().resource_mut::<Clockwork>().paused = true;
        let second = |app: &mut App| {
            let mut texts = app.world_mut().query_filtered::<&Text, With<OverlayText>>();
            let text = &texts.single(app.world()).unwrap().0;
            text.lines().nth(1).map(str::to_owned)
        };
        app.update();
        assert_eq!(second(&mut app), None);
        crate::player::tests::frames(&mut app, 40);
        let fps = "FPS 60, 1-%-Tief 60 (10 s)";
        assert_eq!(second(&mut app).unwrap(), fps);

        // Wer nahe am Fokus in LOD 0 geht, findet keinen Weg.
        app.world_mut()
            .resource_scope(|world, content: Mut<Content>| {
                let registry = &content.registry;
                let (gb, furn) = city_graybox::furnish_registry(registry, "mini").unwrap();
                let (def, plan) = (registry.district("mini"), registry.district_layout("mini"));
                let geometry = city_graybox::nav_geometry(def.unwrap(), plan.unwrap(), &gb, &furn);
                let sim = &mut world.resource_mut::<Sim>().0;
                sim.set_nav(std::sync::Arc::new(NoWay), geometry).unwrap();
                while sim.nav_stats().stuck() == 0 {
                    assert!(sim.now() < SimTime::at(1, 12, 0), "kein Festhänger");
                    sim.step();
                }
            });
        app.update();
        let line = second(&mut app).unwrap();
        let n = app.world().resource::<Sim>().0.nav_stats().stuck();
        let start = format!("{fps} · Festhänger {n} · zuletzt ");
        assert!(line.starts_with(&start), "{line}");
    }

    /// Mit `--x1` steht die Stufe im Overlay, auch in der Pause, denn auch dort
    /// wirkt die Taste `X`. Ohne `--x1` bleibt der Text, wie er war. Beide Zeilen
    /// passen auch mit den größten Zahlen von `mini` ins Fenster, nach Wochen in
    /// der längsten Pause.
    #[test]
    fn x1_im_overlay() {
        let counters = SceneCounters {
            visible: 20,
            travelling: 20,
            outside: 10,
            full: 20,
        };
        let scene = scene(counters, "Di 07:34");
        let cut = ViewCut {
            floor: None,
            covers: true,
            levels: vec![0, 1, 2],
        };
        // Der längste mögliche Name am Ort mit dem längsten Namen.
        let names = crate::walk_tests::registry().names.unwrap();
        let longest = |names: &mut dyn Iterator<Item = String>| {
            let name = names.max_by_key(|n| n.chars().count());
            name.unwrap()
        };
        let stuck = format!(
            "Festhänger 1 000 · zuletzt {} {} in Arbeitsplätze außerhalb, Mo 07:12",
            longest(&mut names.female.iter().chain(&names.male).cloned()),
            longest(&mut names.family.iter().cloned()),
        );
        let start = |clock: &Clockwork| {
            let fps = Some((1_440.0, 1_100.0));
            let text = overlay_text(&scene, clock, &cut, 9_263_280, fps, Some(&stuck));
            text.lines().for_each(assert_fits);
            text.split_once(" · alle").unwrap().0.to_owned()
        };
        let mut clock = Clockwork::new(TimeScale::X1);
        assert_eq!(start(&clock), "Di 07:34 · 1×");
        clock.compare(20);
        assert_eq!(start(&clock), "Di 07:34 · 1× = 1:10, 1,25 m/s");
        clock.next_x1();
        assert_eq!(start(&clock), "Di 07:34 · 1× = 1:12, 1,5 m/s");
        clock.next_x1();
        assert_eq!(start(&clock), "Di 07:34 · 1× = 1:15, 1,875 m/s");
        clock.paused = true;
        assert_eq!(start(&clock), "Di 07:34 · Pause (1× = 1:15, 1,875 m/s)");
        clock.paused = false;
        clock.scale = TimeScale::X5;
        assert_eq!(start(&clock), "Di 07:34 · 5×");
    }
}
