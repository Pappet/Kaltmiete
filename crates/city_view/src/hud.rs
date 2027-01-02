//! Felder und Beschriftungen als Bevy-UI (Aufgabe 3.3, Entwurf M3 §1.6,
//! E8; kein egui im Spiel).
//!
//! - Die UI-Wurzel trägt `UiTargetCamera` der Beobachterkamera. So landet
//!   sie auch im Aufnahme-Bild, das die Kamera ohne Fenster in ein `Image`
//!   rendert.
//! - Jede Ecke hat eine Aufgabe, damit nichts übereinanderliegt: oben links Uhr
//!   und Tempo, oben in der Mitte der Kompass (`compass`) und darunter ([`TopColumn`]),
//!   warum es nicht weitergeht, und die Einblendung bei neuer Post, oben rechts die Werte
//!   für die Fehlersuche (Taste `F7`), unten links die Tasten (`H`), unten rechts der
//!   Bewohner im Blick (`inspect`). Mit Spieler liegen das offene Postfach (`post_hud`), die
//!   Vermietung (`letting_hud`) und der Kasten zum Warten und Schlafen (`lapse_hud`) am Platz der Werte.
//! - Werte und Tastenliste sind anfangs zu. Aufnahmen ohne Spieler zeigen die Werte ohne
//!   Bildrate und Festhänger; mit Spieler stehen die Zahlen zur Fehlersuche nur hinter
//!   `F7`. Tasten zeigt keine Aufnahme. Den Wortlaut der Werte gibt
//!   `city_scene::value_lines` vor.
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
use city_scene::{ValueData, stuck_text, value_lines};

use crate::act::Doing;
use crate::agents::{Capsules, capsule_shown};
use crate::autopilot;
use crate::bridge::{Clockwork, Content, CurrentScene, Sim, scale_text};
use crate::camera::FlyCam;
use crate::figures::show::Figures;
use crate::frames::FrameTimes;
use crate::graybox::{Occluders, ViewCut};
use crate::lapse::{Resting, settle};
use crate::lapse_text;
use crate::letting::Lettings;
use crate::menu::{KEY_ROW, Menu};
use crate::player::ViewMode;
use crate::post::Post;

/// Beschriftungen nur bis zu diesem Abstand zur Kamera (Meter). Der Entwurf
/// nennt 30 m; die Kamerapunkte „Haus A“ und „Bäckerei“ liegen 30–35 m vor
/// den Räumen.
pub const LABEL_RANGE: f32 = 40.0;

/// Schriftgröße der Beschriftungen und der Felder (logische Pixel).
pub const LABEL_SIZE: f32 = 13.0;

/// Taste der Werte in der Liste.
const VALUE_KEY: &str = "F7";
/// Zeile zum Zeiger in der Liste.
const CLICK: &str = "Klick";
/// Zeile der Ziffern in der Liste.
const TEMPO_KEYS: &str = "1–5";

/// Tasten je Ansicht mit ihrer Wirkung, für die Liste unten links. Die Prüftasten
/// `N` und `G` und das `X` von `--x1` stehen nur in `docs/compat.md`.
pub const fn key_list(mode: ViewMode) -> &'static [(&'static str, &'static str)] {
    match mode {
        ViewMode::Observer => &[
            ("Tab", "zu Fuß gehen"),
            ("WASD Q E", "fliegen, mit Umschalt schneller"),
            ("Mausrad", "Flugtempo"),
            ("Pfeile", "umsehen, auch rechte Maustaste"),
            ("F1–F6", "feste Kamerapunkte"),
            ("F", "Bewohner unter der Maus folgen"),
            ("Bild↑ Bild↓", "Stockwerk, auch R und V"),
            ("C", "Decken und Dächer"),
            ("M", "Möbel"),
            (TEMPO_KEYS, "Tempo 1×, 5×, 20×, 120×, Max"),
            ("Leertaste", "Pause"),
            ("T", "Tageslicht oder Arbeitslicht"),
            ("L", "Namen"),
            (VALUE_KEY, "Werte"),
        ],
        ViewMode::FirstPerson => &[
            ("Tab", "Beobachter"),
            ("WASD", "gehen, mit Umschalt rennen"),
            ("Maus", "umsehen, auch mit den Pfeilen"),
            (CLICK, "Maus fangen, Esc gibt sie frei"),
            (TEMPO_KEYS, "Tempo 1×, 5×, 20×, 120×, Max"),
            ("Leertaste", "Pause"),
            ("T", "Tageslicht oder Arbeitslicht"),
            ("L", "Namen"),
            (VALUE_KEY, "Werte"),
        ],
    }
}

/// Tasten zu Fuß, die nur mit einem Spieler im Viertel etwas tun.
pub const ACT_KEYS: [(&str, &str); 4] = [
    ("E Q", "beginnen, Türen, Licht · wählen"),
    ("I V", "Tasche · ablegen, halten zeigt wo"),
    ("F", "abbrechen, Ware zurücklegen"),
    ("P M", "Postfach · Vermietung im Haus"),
];

/// Text unten links: zu nur das Nötigste, offen die ganze Liste. Wer spielt, liest dort, womit er
/// geht, etwas tut und an seine Post kommt. Ohne Spieler beginnt es im Dunkeln, darum steht dann
/// das Arbeitslicht da. `plays`: Es gibt einen Spieler, `menu`: und ein Menü.
pub fn help_text(mode: ViewMode, open: bool, plays: bool, menu: bool) -> String {
    if !open {
        return match mode {
            ViewMode::Observer => "H Tasten · Tab zu Fuß · T Arbeitslicht",
            ViewMode::FirstPerson if plays => "WASD gehen · E nutzen · P Postfach · H Tasten",
            ViewMode::FirstPerson => "H Tasten · Tab Beobachter · T Arbeitslicht",
        }
        .to_owned();
    }
    let (walk, rest) = key_list(mode).split_at(2);
    let act: &[_] = match mode {
        ViewMode::FirstPerson if plays => &ACT_KEYS,
        _ => &[],
    };
    // Mit Spieler gelten die Ziffern zu Fuß dem Warten und Schlafen.
    let own = |row: &(&str, _)| row.0 == TEMPO_KEYS && !act.is_empty();
    let rows = [
        walk,
        act,
        autopilot::key_row(plays),
        rest,
        &[("H", "Liste schließen")],
    ]
    .concat();
    let rows = rows.iter();
    let rows = rows.map(|row| match row {
        row if own(row) => &lapse_text::KEY_ROW,
        // Für eine eigene Zeile ist die Liste schon zu lang.
        (VALUE_KEY, _) if menu => &KEY_ROW,
        (CLICK, _) if menu => &(CLICK, "Maus fangen, Esc: Menü"),
        row => row,
    });
    let rows: Vec<_> = rows.map(|(key, what)| format!("{key:<13}{what}")).collect();
    rows.join("\n")
}

/// Hinweis in First-Person, solange der Spieler wegen des Takts nicht gehen kann. Beim
/// Warten und Schlafen steht statt „Zeitraffer“ [`Resting::line`]. `holds`: Eine
/// Interaktion hält ihn, dann geht er auch bei 1× nicht.
pub fn walk_hint(mode: ViewMode, clock: &Clockwork, holds: bool) -> Option<&'static str> {
    if mode == ViewMode::Observer {
        None
    } else if clock.paused {
        Some("Pause – Leertaste")
    } else if clock.scale != TimeScale::X1 && holds {
        Some("Zeitraffer – Taste 1 geht auf 1×")
    } else if clock.scale != TimeScale::X1 {
        Some("Zeitraffer – WASD geht wieder bei 1×")
    } else {
        None
    }
}
/// Schriftgröße der Uhr und des Hinweises (logische Pixel).
pub const CLOCK_SIZE: f32 = 22.0;
const HINT_SIZE: f32 = 16.0;
/// Platz der offenen Tastenliste über dem unteren Rand. Darüber beginnt, auch in niedrigen
/// Fenstern, der Platz der Spalte oben links.
pub const HELP_HEIGHT: f32 = 250.0;
/// Oberkante der Spalte unter dem Kompass und ihre höchste Breite.
pub const TOP_COLUMN: f32 = 60.0;
pub const TOP_COLUMN_WIDTH: f32 = 240.0;
/// Abstand der Felder vom Bildrand.
pub const MARGIN: f32 = 8.0;
/// Platz der offenen Tastenliste; rechts davon beginnt der des Bewohnerfelds.
pub const HELP_WIDTH: f32 = 376.0;
/// Höchste Breite des Wertefelds; längere Zeilen brechen um.
const VALUES_WIDTH: f32 = 252.0;

/// Breite eines Zeichens in Hack (dicktengleich) als Anteil der Schriftgröße.
pub const CHAR_WIDTH: f32 = 0.602;

/// Hintergrund der Texte: dunkel und halbtransparent, denn Himmel und
/// Wände sind hell.
pub const TEXT_BACKGROUND: Color = Color::srgba(0.05, 0.05, 0.08, 0.62);

/// Kasten der Anzeige, hinter dem keine Namen schimmern sollen (`act_hud::collect_boxes`).
#[derive(Component)]
pub struct HudBox;

/// Hintergrund eines Kastens, für jeden Kasten über dem Bild.
pub fn text_box() -> impl Bundle {
    (HudBox, BackgroundColor(TEXT_BACKGROUND))
}

/// Fällt auf: Marke des Kompasses, knappe Bedürfnisse, Status-Effekte.
pub const NOTICE: Color = Color::srgb(1.0, 0.85, 0.3);
/// Dringend: kritische Bedürfnisse. Auch der Norden am Kompass.
pub const ALARM: Color = Color::srgb(1.0, 0.62, 0.55);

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

/// Uhr, erste Zeile der Spalte oben links; `act_hud` hängt darunter die Zeilen des
/// Spielers an.
#[derive(Component)]
pub struct ClockText;

#[derive(Component)]
struct StateText;

#[derive(Component)]
struct ValuesText;

#[derive(Component)]
struct HelpText;

/// Welche Felder offen sind: Tastenliste (`H`) und Werte (`F7`).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Panels {
    help: bool,
    pub values: bool,
}

#[derive(Component)]
struct HintText;

/// Mittige Spalte unter dem Kompass. In Aufnahmen gibt es sie nur mit Spieler.
#[derive(Component)]
pub struct TopColumn;

/// Über so viele Sekunden mittelt das Wertefeld die Bildrate.
const FPS_WINDOW: f64 = 10.0;
/// So oft rechnet es sie neu (Sekunden), sonst wäre sie nicht zu lesen.
const FPS_EVERY: f32 = 0.5;

/// Bildrate der letzten Sekunden für das Wertefeld.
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
            .init_resource::<Panels>()
            .add_systems(
                Update,
                (
                    panel_keys,
                    label_keys,
                    update_help
                        .after(crate::bridge::BridgeSet::Tick)
                        .after(settle)
                        .after(panel_keys),
                    place_labels.after(crate::graybox::apply_cut),
                    (update_status, update_values.after(panel_keys))
                        .after(crate::bridge::BridgeSet::Scene)
                        .after(crate::graybox::apply_cut),
                ),
            );
    }
}

/// Startup (nach dem Anlegen der Kamera): Schrift, UI-Wurzel und Felder.
pub fn spawn(
    mut commands: Commands,
    mut fonts: ResMut<Assets<Font>>,
    cams: Query<Entity, With<FlyCam>>,
    clock: Res<Clockwork>,
    (doing, resting): (Option<Res<Doing>>, Option<Res<Resting>>),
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
    let text = |size: f32, color: Color| {
        (
            Text::new(""),
            TextFont {
                font: font.clone().into(),
                font_size: FontSize::Px(size),
                ..default()
            },
            TextColor(color),
        )
    };
    let soft = Color::srgb(0.9, 0.9, 0.9);
    let panel = |node: Node| {
        (
            Node {
                position_type: PositionType::Absolute,
                padding: UiRect::axes(px(8), px(4)),
                ..node
            },
            text_box(),
            GlobalZIndex(10),
            ChildOf(root),
        )
    };
    commands
        .spawn(panel(Node {
            left: px(MARGIN),
            top: px(MARGIN),
            flex_direction: FlexDirection::Column,
            ..default()
        }))
        .with_children(|status| {
            status.spawn((ClockText, text(CLOCK_SIZE, Color::WHITE)));
            status.spawn((StateText, text(LABEL_SIZE, soft)));
        });
    commands.spawn((
        ValuesText,
        text(LABEL_SIZE, soft),
        panel(Node {
            right: px(MARGIN),
            top: px(MARGIN),
            max_width: px(VALUES_WIDTH),
            ..default()
        }),
        Visibility::Hidden,
    ));
    if !clock.held {
        commands.spawn((
            HelpText,
            text(LABEL_SIZE, soft),
            panel(Node {
                left: px(MARGIN),
                bottom: px(MARGIN),
                ..default()
            }),
        ));
    }
    if !clock.held || doing.is_some() {
        let column = commands
            .spawn((
                TopColumn,
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100),
                    top: px(TOP_COLUMN),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: px(4),
                    ..default()
                },
                GlobalZIndex(10),
                ChildOf(root),
            ))
            .id();
        if !clock.held || resting.is_some() {
            commands.spawn((
                HintText,
                text(HINT_SIZE, Color::WHITE),
                TextLayout::justify(Justify::Center),
                Node {
                    padding: UiRect::axes(px(8), px(4)),
                    max_width: px(TOP_COLUMN_WIDTH),
                    ..default()
                },
                text_box(),
                Visibility::Hidden,
                ChildOf(column),
            ));
        }
    }
    commands.insert_resource(HudRoot(root));
    commands.insert_resource(Labels { on: true, font });
}

fn panel_keys(keys: Option<Res<ButtonInput<KeyCode>>>, mut panels: ResMut<Panels>) {
    let Some(keys) = keys else {
        return;
    };
    if keys.just_pressed(KeyCode::KeyH) {
        panels.help = !panels.help;
    }
    if keys.just_pressed(KeyCode::F7) {
        panels.values = !panels.values;
    }
}

/// Tasten und Hinweis nach Ansicht und Takt.
fn update_help(
    mode: Res<ViewMode>,
    panels: Res<Panels>,
    clock: Res<Clockwork>,
    (doing, resting): (Option<Res<Doing>>, Option<Res<Resting>>),
    menu: Option<Res<Menu>>,
    mut help: Query<&mut Text, (With<HelpText>, Without<HintText>)>,
    mut hint: Query<(&mut Text, &mut Visibility), With<HintText>>,
) {
    if mode.is_changed() || panels.is_changed() {
        for mut text in &mut help {
            text.0 = help_text(*mode, panels.help, doing.is_some(), menu.is_some());
        }
    }
    let line = resting.as_ref().and_then(|r| r.line.as_deref());
    let line = line.filter(|_| *mode == ViewMode::FirstPerson && !clock.paused);
    let holds = doing.is_some_and(|d| d.holds());
    // Eine Aufnahme hat kein Tempo und keine Pause.
    let hint_of_clock = || walk_hint(*mode, &clock, holds).filter(|_| !clock.held);
    let now = line.or_else(hint_of_clock);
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

/// Bildrechtecke der Bewohner-Beschriftungen dieses Frames; die
/// Möbel-Beschriftungen weichen ihnen aus.
#[derive(Resource, Clone, Debug, Default)]
pub struct AgentLabelRects(pub Vec<Rect>);

/// Bildrechtecke der Kästen der Anzeige im letzten Frame (`act_hud::collect_boxes`). Nur
/// mit Spieler; ohne sie liegen Beschriftungen auch hinter den Kästen.
#[derive(Resource, Clone, Debug, Default)]
pub struct HudBoxes(pub Vec<Rect>);

/// Setzt Text und Bildposition jeder Beschriftung (über dem Kopf, mittig).
///
/// Gezeigt wird eine Beschriftung nur, wenn ihre Kapsel auf einem gezeigten
/// Stockwerk steht, höchstens [`LABEL_RANGE`] entfernt ist und zwischen
/// Kamera und Kopf keine gezeigte Box der Graubox liegt. Überlappt sie eine
/// nähere, rückt sie nach oben. Läge sie dann hinter einem Kasten der Anzeige
/// ([`HudBoxes`]), fehlt sie: Ihr Text schimmerte durch. Sie fehlt auch, wenn
/// oben kein Platz mehr ist.
#[allow(clippy::too_many_arguments)]
pub fn place_labels(
    scene: Res<CurrentScene>,
    (capsules, figures): (Res<Capsules>, Res<Figures>),
    labels: Res<Labels>,
    cut: Res<ViewCut>,
    occluders: Res<Occluders>,
    (mut rects, boxes): (ResMut<AgentLabelRects>, Option<Res<HudBoxes>>),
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
    let boxes = boxes.map_or(Vec::new(), |b| b.0.clone());

    // Kandidaten mit Abstand, nächste zuerst (bei Gleichstand nach AgentId).
    let mut candidates = Vec::new();
    for v in &scene.0.agents {
        let Some(e) = capsules.0.get(&v.agent) else {
            continue;
        };
        let top = figures.body(v).top;
        let head = top - Vec3::Y * 0.2;
        let anchor = top + Vec3::Y * 0.25;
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
        // Zwischen zwei Tätigkeiten bleibt der Name allein.
        let name = v.label.strip_suffix(" · —").unwrap_or(&v.label);
        if text.0 != name {
            name.clone_into(&mut text.0);
        }
        let size = computed.size() * computed.inverse_scale_factor();
        let mut rect = label_rect(p, size, viewport);
        for _ in 0..6 {
            if !placed.iter().any(|r| !r.intersect(rect).is_empty()) {
                break;
            }
            rect.min.y -= size.y + 1.0;
            rect.max.y -= size.y + 1.0;
        }
        let above = rect.min.y < 0.0;
        if above || boxes.iter().any(|b| !b.intersect(rect).is_empty()) {
            continue;
        }
        shown.insert(v.agent);
        if size.x > 0.0 {
            placed.push(rect);
        }
        set_position(&mut node, rect.min);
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
    // Auch Möbel-Beschriftungen bleiben von den Kästen weg.
    placed.extend(boxes);
    rects.0 = placed;
}

/// Die Stufe 1× beim Vergleich: Zeitfaktor und Gehtempo, „1× = 1:10, 1,25 m/s“.
pub fn x1_text(x1: u32) -> String {
    let ratio = u64::from(x1) / SimTime::TICKS_PER_SECOND;
    let speed = f64::from(x1) / WALK_TICKS_PER_METER;
    format!("1× = 1:{ratio}, {speed} m/s").replace('.', ",")
}

/// Uhr oben links. In Aufnahmen mit Sekunden: Bilder derselben Minute
/// unterscheiden sich.
fn clock_line(scene: &CurrentScene, clock: &Clockwork, tick: u64) -> String {
    if clock.held {
        city_scene::clock_text_seconds(SimTime::from_ticks(tick))
    } else {
        scene.0.clock.clone()
    }
}

/// Zeilen unter der Uhr: Tempo, im Beobachter der Schnitt und, sobald es welche
/// gibt, die Zahl der Festhänger; Näheres steht bei den Werten.
fn state_text(clock: &Clockwork, cut: Option<&ViewCut>, stuck: u64) -> String {
    let scale = if clock.compare_x1 && clock.scale == TimeScale::X1 {
        x1_text(clock.x1)
    } else {
        scale_text(clock.scale).to_owned()
    };
    let mut lines = vec![if clock.held {
        "Aufnahme".to_owned()
    } else if clock.paused {
        format!("Pause ({scale})")
    } else {
        scale
    }];
    lines.extend(cut.map(ViewCut::label));
    if stuck > 0 && !clock.held {
        lines.push(format!("Festhänger {stuck} (F7)"));
    }
    lines.join("\n")
}

/// Platz einer Beschriftung von `size` Pixeln mittig über dem Bildpunkt `p`. Am Rand des Bilds
/// (`viewport`) rückt sie ganz hinein; ist es schmaler als sie, zählt ihr Anfang.
pub fn label_rect(p: Vec2, size: Vec2, viewport: Vec2) -> Rect {
    let at = Vec2::new(p.x - size.x / 2.0, p.y - size.y);
    let at = at.min(viewport - size).max(Vec2::ZERO);
    Rect::from_corners(at, at + size)
}

/// Setzt die Bildposition nur bei Änderung, sonst ordnete Bevy die Anzeige in jedem Frame neu.
pub fn set_position(node: &mut Mut<Node>, at: Vec2) {
    let (left, top) = (px(at.x), px(at.y));
    if (node.left, node.top) != (left, top) {
        (node.left, node.top) = (left, top);
    }
}

/// Setzt einen Text nur bei Änderung, sonst ordnete Bevy die Anzeige in jedem Frame neu.
pub fn set_text(text: &mut Mut<Text>, now: String) {
    if text.0 != now {
        text.0 = now;
    }
}

fn update_status(
    scene: Res<CurrentScene>,
    clock: Res<Clockwork>,
    (cut, mode): (Res<ViewCut>, Res<ViewMode>),
    (sim, doing): (Res<Sim>, Option<Res<Doing>>),
    mut clocks: Query<&mut Text, (With<ClockText>, Without<StateText>)>,
    mut states: Query<&mut Text, With<StateText>>,
) {
    let time = clock_line(&scene, &clock, sim.0.now().ticks());
    let cut = (*mode == ViewMode::Observer).then_some(&*cut);
    // Mit Spieler stehen die Festhänger nur bei den Werten.
    let stuck = if doing.is_some() {
        0
    } else {
        sim.0.nav_stats().stuck()
    };
    let state = state_text(&clock, cut, stuck);
    for mut t in &mut clocks {
        set_text(&mut t, time.clone());
    }
    for mut t in &mut states {
        set_text(&mut t, state.clone());
    }
}

/// Text des Wertefelds, `None` heißt zu. In Aufnahmen (`held`) ist es immer offen, aber ohne
/// Bildrate und Festhänger: Die Bildrate hängt dort an Lavapipe, und die Bilder
/// einer Serie bleiben vergleichbar.
fn values_text(open: bool, held: bool, values: ValueData) -> Option<String> {
    let shown = ValueData {
        fps: values.fps.filter(|_| !held),
        stuck: values.stuck.filter(|_| !held),
        ..values
    };
    (open || held).then(|| value_lines(&shown).join("\n"))
}

fn update_values(
    time: Res<Time<Real>>,
    (scene, clock, panels): (Res<CurrentScene>, Res<Clockwork>, Res<Panels>),
    (sim, content): (Res<Sim>, Res<Content>),
    (doing, lettings): (Option<Res<Doing>>, Option<Res<Lettings>>),
    (post, resting): (Option<Res<Post>>, Option<Res<Resting>>),
    mut fps: ResMut<RecentFps>,
    mut values: Query<(&mut Text, &mut Visibility), With<ValuesText>>,
) {
    fps.frame(time.delta_secs());
    let stuck = stuck_text(&sim.0.nav_stats(), &sim.0, &content.layout);
    let data = ValueData {
        counters: scene.0.counters,
        tick: sim.0.now().ticks(),
        fps: fps.shown,
        stuck: stuck.as_deref(),
    };
    // Bilder mit Spieler zeigen, was er im Spiel sieht.
    let now = values_text(panels.values, clock.held && doing.is_none(), data);
    // Dort liegen auch das Postfach, die Vermietung und der Wecker.
    let covered = post.is_some_and(|p| p.open)
        || lettings.is_some_and(|l| l.open)
        || resting.is_some_and(|r| r.panel.is_some());
    let now = now.filter(|_| !covered);
    for (mut text, mut vis) in &mut values {
        let Some(now) = &now else {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        };
        set_text(&mut text, now.clone());
        vis.set_if_neq(Visibility::Inherited);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use city_nav::{
        AgentShape, NavBackend, NavBuildInput, NavError, NavMeshData, NavPath, NavSettings, TileId,
    };
    use city_nav_grid::GridBackend;
    use city_scene::{Scene, SceneCounters};

    /// Breite eines Textes in Hack (dicktengleich, Vorschub 0,602 em), ohne Rand.
    fn text_width(text: &str, size: f32) -> f32 {
        let chars = text.lines().map(|l| l.chars().count()).max().unwrap_or(0);
        chars as f32 * CHAR_WIDTH * size
    }

    /// Schmalstes Fenster, in dem sich oben nichts überdeckt.
    const NARROW: f32 = 800.0;

    /// Tasten der Liste sind nicht doppelt vergeben, und die Liste passt in ihren
    /// Platz, auch in einem niedrigen Fenster unter die Spalte oben links.
    #[test]
    fn key_list_fits() {
        for mode in [ViewMode::Observer, ViewMode::FirstPerson] {
            let act: &[_] = match mode {
                ViewMode::Observer => &[],
                ViewMode::FirstPerson => &ACT_KEYS,
            };
            let all = key_list(mode)
                .iter()
                .chain(act)
                .chain(autopilot::key_row(true));
            let mut keys: Vec<_> = all.map(|(key, _)| *key).collect();
            assert!(keys.iter().all(|k| k.chars().count() < 12), "{mode:?}");
            for key in ["Tab", "T", "L", "F7", "Leertaste"] {
                assert!(keys.contains(&key), "{mode:?}: {key}");
            }
            let n = keys.len();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), n, "{mode:?}");
            let open = help_text(mode, true, true, true);
            assert_eq!(open.lines().count(), n + 1);
            let width = text_width(&open, LABEL_SIZE) + 16.0;
            assert!(width <= HELP_WIDTH, "{mode:?}: {width} px");
            if mode == ViewMode::FirstPerson {
                // Bevys Zeilenhöhe ist das 1,2-Fache der Schriftgröße.
                let height = (n + 1) as f32 * 1.2 * LABEL_SIZE + 8.0;
                assert!(MARGIN + height <= HELP_HEIGHT, "{height} px");
            }
            for plays in [false, true] {
                let short = help_text(mode, false, plays, plays);
                let width = text_width(&short, LABEL_SIZE) + 16.0;
                assert!(width <= HELP_WIDTH, "{short}: {width} px");
                // Ohne Spieler beginnt es im Dunkeln: Das Arbeitslicht muss dabeistehen.
                let on_foot = plays && mode == ViewMode::FirstPerson;
                assert_eq!(short.contains("T Arbeitslicht"), !on_foot, "{short}");
                let first = ["WASD gehen", "E nutzen", "P Postfach"];
                assert!(
                    !on_foot || first.iter().all(|k| short.contains(k)),
                    "{short}"
                );
                assert!(short.contains("H Tasten"), "{short}");
            }
        }
        // `F` folgt nur im Beobachter.
        assert!(help_text(ViewMode::Observer, true, false, false).contains("folgen"));
        assert!(!help_text(ViewMode::FirstPerson, true, false, false).contains("folgen"));
        // Beginnen und Abbrechen gibt es nur zu Fuß und mit Spieler.
        for (mode, plays) in [
            (ViewMode::Observer, true),
            (ViewMode::FirstPerson, false),
            (ViewMode::FirstPerson, true),
        ] {
            let want = plays && mode == ViewMode::FirstPerson;
            assert_eq!(
                help_text(mode, true, plays, plays).contains("beginnen"),
                want
            );
            assert_eq!(
                help_text(mode, true, plays, plays).contains("Postfach"),
                want
            );
            // Mit Spieler warten die Ziffern zu Fuß, sonst stellen sie das Tempo.
            let help = help_text(mode, true, plays, plays);
            assert_eq!(help.contains("warten, schlafen"), want);
            assert_eq!(help.contains(TEMPO_KEYS), !want);
        }
    }

    #[test]
    fn hint_tells_why_the_player_stands() {
        let mut clock = Clockwork::new(TimeScale::X20);
        assert_eq!(walk_hint(ViewMode::Observer, &clock, false), None);
        let hint = walk_hint(ViewMode::FirstPerson, &clock, false);
        assert!(hint.unwrap().starts_with("Zeitraffer"));
        let hint = walk_hint(ViewMode::FirstPerson, &clock, true).unwrap();
        assert!(hint.contains("Taste 1") && !hint.contains("WASD"), "{hint}");
        clock.paused = true;
        let hint = walk_hint(ViewMode::FirstPerson, &clock, false);
        assert!(hint.unwrap().starts_with("Pause"));
        clock = Clockwork::new(TimeScale::X1);
        assert_eq!(walk_hint(ViewMode::FirstPerson, &clock, false), None);
    }

    fn cut(floor: Option<i8>) -> ViewCut {
        ViewCut {
            floor,
            covers: false,
            levels: vec![0, 1, 2],
        }
    }

    #[test]
    fn status_shows_clock_speed_and_cut() {
        let scene = CurrentScene(Scene {
            agents: Vec::new(),
            counters: SceneCounters::default(),
            clock: "Di 04:52".into(),
        });
        let cut = cut(Some(2));
        let mut clock = Clockwork::new(TimeScale::X5);
        assert_eq!(clock_line(&scene, &clock, 1), "Di 04:52");
        assert_eq!(state_text(&clock, Some(&cut), 0), "5×\nbis 2. OG");
        assert_eq!(state_text(&clock, None, 2), "5×\nFesthänger 2 (F7)");
        clock.paused = true;
        assert_eq!(state_text(&clock, None, 0), "Pause (5×)");
        // Aufnahmen zeigen Sekunden und keine Festhänger.
        clock.held = true;
        let tick = SimTime::at(1, 4, 47).ticks() + 11;
        assert_eq!(clock_line(&scene, &clock, tick), "Di 04:47:05");
        assert_eq!(state_text(&clock, Some(&cut), 2), "Aufnahme\nbis 2. OG");
    }

    /// Aufnahmen zeigen die Werte immer, aber nichts, was am Rechner hängt.
    #[test]
    fn values_in_captures_do_not_depend_on_the_machine() {
        let data = ValueData {
            counters: SceneCounters::default(),
            tick: 1,
            fps: Some((143.4, 96.7)),
            stuck: Some("Festhänger 2"),
        };
        assert_eq!(values_text(false, false, data), None);
        let window = values_text(true, false, data).unwrap();
        assert!(window.contains("FPS 143") && window.contains("Festhänger 2"));
        let held = "sichtbar 0 · unterwegs 0\nAußenwelt 0 · LOD 0: 0\nTick 1";
        for open in [false, true] {
            assert_eq!(values_text(open, true, data).as_deref(), Some(held));
        }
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

    /// Kamera eines Bilds von 1280 × 720 Pixeln.
    pub(crate) fn camera() -> Camera {
        let mut camera = Camera::default();
        camera.computed.clip_from_view = Projection::default().get_clip_from_view();
        camera.computed.target_info = Some(bevy::camera::RenderTargetInfo {
            physical_size: UVec2::new(1280, 720),
            scale_factor: 1.0,
        });
        camera
    }

    /// Ein Bewohner mit einem Schild von `size` Pixeln, die Kamera bei `at`.
    fn labelled(
        v: &city_scene::AgentVisual,
        figures: Figures,
        at: Transform,
        anchor: Vec3,
        size: Vec2,
    ) -> (World, Entity) {
        let mut world = World::new();
        let node = ComputedNode {
            size,
            ..ComputedNode::DEFAULT
        };
        let label = (AgentLabel, Node::default(), Text::new(""), node);
        let label = world.spawn(label).id();
        let entities = crate::agents::CapsuleEntities {
            capsule: Entity::PLACEHOLDER,
            label,
        };
        world.insert_resource(Capsules([(v.agent, entities)].into()));
        world.insert_resource(CurrentScene(Scene {
            agents: vec![v.clone()],
            counters: SceneCounters::default(),
            clock: String::new(),
        }));
        world.insert_resource(Labels {
            on: true,
            font: default(),
        });
        world.insert_resource(cut(None));
        world.insert_resource(figures);
        world.init_resource::<Occluders>();
        world.init_resource::<AgentLabelRects>();
        let pose = crate::camera::CamPoint::looking(at.translation, anchor);
        world.spawn((camera(), at, FlyCam::new(&pose)));
        (world, label)
    }

    /// Steht alles, fasst `system` den Knoten nicht an: Jede Änderung ordnete die ganze Anzeige
    /// neu (Issue #259). Bewegt sich die Kamera, folgt er wieder, sofern er zu sehen ist.
    pub(crate) fn assert_stands_still<M>(
        world: &mut World,
        label: Entity,
        system: impl IntoSystem<(), (), M> + Copy + 'static,
    ) {
        let node = |world: &World| {
            let node = world.entity(label).get_ref::<Node>().unwrap();
            (node.last_changed(), node.left)
        };
        let before = node(world);
        world.increment_change_tick();
        world.run_system_cached(system).unwrap();
        assert_eq!(node(world), before);
        let mut cams = world.query_filtered::<&mut Transform, With<FlyCam>>();
        cams.single_mut(world).unwrap().translation.x += 0.1;
        world.run_system_cached(system).unwrap();
        if world.get::<Visibility>(label) != Some(&Visibility::Hidden) {
            assert_ne!(node(world).1, before.1);
        }
    }

    /// Ein Schild, das einen Kasten der Anzeige träfe, fehlt, und Möbel-Beschriftungen
    /// erfahren von den Kästen. Ohne Spieler gibt es `HudBoxes` nicht, und es bleibt.
    #[test]
    fn labels_do_not_shine_through_boxes() {
        let v = crate::agents::tests::visual(None, 0, 0.0);
        let foot = Vec3::new(v.position.x, v.position.y, v.position.z);
        let anchor = foot + Vec3::Y * (crate::agents::capsule_top(&v) + 0.25);
        let at = Transform::from_translation(anchor + 6.0 * Vec3::Z);
        let size = Vec2::new(100.0, 18.0);
        // Der Anker liegt in der Bildmitte.
        let own = Rect::new(590.0, 342.0, 690.0, 360.0);
        let near = Rect::new(400.0, 300.0, 595.0, 400.0);
        let far = Rect::new(400.0, 300.0, 580.0, 400.0);
        for (boxes, shown, rects) in [
            (None, true, vec![own]),
            (Some(vec![]), true, vec![own]),
            (Some(vec![far]), true, vec![own, far]),
            (Some(vec![far, near]), false, vec![far, near]),
        ] {
            let (mut world, label) = labelled(&v, Figures::default(), at, anchor, size);
            if let Some(boxes) = boxes {
                world.insert_resource(HudBoxes(boxes));
            }
            world.run_system_cached(place_labels).unwrap();
            let vis = *world.get::<Visibility>(label).unwrap();
            assert_eq!(vis != Visibility::Hidden, shown, "{rects:?}");
            let got = &world.resource::<AgentLabelRects>().0;
            assert_eq!(got.len(), rects.len());
            for (got, want) in got.iter().zip(&rects) {
                assert!((got.min - want.min).length() < 0.1, "{got:?} {want:?}");
                assert!((got.max - want.max).length() < 0.1, "{got:?} {want:?}");
            }
            // Der Text ist trotzdem gesetzt, sonst stimmte seine Größe nicht.
            assert_eq!(world.get::<Text>(label).unwrap().0, v.label);
            assert_stands_still(&mut world, label, place_labels);
        }
    }

    /// Am Bildrand rückt ein Schild ganz ins Bild, und Möbel-Beschriftungen erfahren von seinem
    /// Platz dort.
    #[test]
    fn labels_stay_in_the_picture() {
        let v = crate::agents::tests::visual(None, 0, 0.0);
        let foot = Vec3::new(v.position.x, v.position.y, v.position.z);
        let anchor = foot + Vec3::Y * (crate::agents::capsule_top(&v) + 0.25);
        let size = Vec2::new(100.0, 18.0);
        // So weit neben der Bildmitte (in Metern) liegt der Anker knapp vor dem Rand.
        for (x, y, min) in [
            (0.0, 0.0, Vec2::new(590.0, 342.0)),
            (-2.48, 0.0, Vec2::new(0.0, 342.0)),
            (2.48, 0.0, Vec2::new(1180.0, 342.0)),
            (-2.48, 2.48, Vec2::ZERO),
        ] {
            let eye = anchor + Vec3::new(-x, -y, 6.0);
            let at = Transform::from_translation(eye);
            let (mut world, label) = labelled(&v, Figures::default(), at, anchor, size);
            world.run_system_cached(place_labels).unwrap();
            assert_eq!(world.get(label), Some(&Visibility::Inherited), "{x}, {y}");
            let [rect] = world.resource::<AgentLabelRects>().0[..] else {
                panic!("ein Schild");
            };
            assert!((rect.min - min).length() < 0.1, "{rect:?}, erwartet {min}");
            assert!((rect.size() - size).length() < 0.1, "{rect:?}");
            let node = world.get::<Node>(label).unwrap();
            assert_eq!((node.left, node.top), (px(rect.min.x), px(rect.min.y)));
        }
    }

    /// Das Schild steht über dem Kopf, den man sieht: um so viel höher als bei der Kapsel,
    /// wie die Figur über ihr steht.
    #[test]
    fn label_follows_the_raised_figure() {
        let v = crate::agents::tests::visual(None, 0, 0.0);
        let foot = Vec3::new(v.position.x, v.position.y, v.position.z);
        let anchor = foot + Vec3::Y * (crate::agents::capsule_top(&v) + 0.25);
        let at = Transform::from_translation(anchor + 6.0 * Vec3::Z);
        let camera = camera();
        let on_screen = |lift: f32| {
            let at = GlobalTransform::from(at);
            camera.world_to_viewport(&at, anchor + Vec3::Y * lift)
        };
        let place = |figures: Figures| {
            let (mut world, label) = labelled(&v, figures, at, anchor, Vec2::ZERO);
            world.run_system_cached(place_labels).unwrap();
            assert_eq!(world.get(label), Some(&Visibility::Inherited));
            let Val::Px(top) = world.get::<Node>(label).unwrap().top else {
                panic!("ohne Lage im Bild");
            };
            top
        };
        for (figures, lift) in [
            (Figures::default(), 0.0),
            (
                Figures::only(v.agent, 0.5, crate::agents::Body::upright()),
                0.5,
            ),
        ] {
            let want = on_screen(lift).unwrap().y;
            let top = place(figures);
            assert!((top - want).abs() < 0.1, "{lift}: {top} statt {want}");
        }
        // Im Liegen steht das Schild über der Körpermitte, nicht über der Kapsel.
        let lying = crate::agents::Body {
            axis: (Vec3::ZERO, 1.7 * Vec3::Z),
            top: 0.1 * Vec3::Y,
        };
        let top = place(Figures::only(v.agent, 0.6, lying));
        let want = on_screen(0.7 - crate::agents::capsule_top(&v)).unwrap().y;
        assert!((top - want).abs() < 0.1, "{top} statt {want}");
        let higher = on_screen(0.0).unwrap().y - on_screen(0.5).unwrap().y;
        assert!(higher > 50.0, "{higher} Pixel");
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

    /// Rechnet, bis jemand festhängt: Wer nahe am Fokus in LOD 0 geht, findet keinen Weg.
    fn strand_someone(app: &mut App) {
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
    }

    /// Mit Spieler stehen Festhänger und Zähler nur hinter `F7`, auch in Aufnahmen. Der
    /// Pausenhinweis steht unter dem Kompass.
    #[test]
    fn player_sees_no_debug_lines() {
        use crate::player::tests::{frames, tap};
        let mut app = crate::doors::tests::player_app_with(|app| {
            app.add_plugins(crate::act::ActPlugin)
                .init_resource::<RecentFps>()
                .init_resource::<Panels>()
                .add_systems(
                    Update,
                    (panel_keys, update_help, update_status, update_values).chain(),
                );
        });
        frames(&mut app, 5);
        app.world_mut().resource_mut::<Clockwork>().paused = true;
        strand_someone(&mut app);
        app.update();
        let open = |app: &mut App| {
            let mut found = app
                .world_mut()
                .query_filtered::<(&Text, &Visibility), With<ValuesText>>();
            let (text, vis) = found.single(app.world()).unwrap();
            (*vis != Visibility::Hidden).then(|| text.0.clone())
        };
        let state = |app: &mut App| {
            let mut found = app.world_mut().query_filtered::<&Text, With<StateText>>();
            found.single(app.world()).unwrap().0.clone()
        };
        assert_eq!(open(&mut app), None);
        assert!(!state(&mut app).contains("Festhänger"));
        tap(&mut app, KeyCode::F7);
        assert!(open(&mut app).unwrap().contains("Festhänger"));
        // Das Postfach liegt am selben Platz.
        app.world_mut().init_resource::<Post>();
        for reads in [true, false] {
            app.world_mut().resource_mut::<Post>().open = reads;
            app.update();
            assert_eq!(open(&mut app).is_none(), reads);
        }
        tap(&mut app, KeyCode::F7);
        tap(&mut app, KeyCode::Tab);
        let mut hints = app
            .world_mut()
            .query_filtered::<(&Text, &Visibility, &ChildOf), With<HintText>>();
        let (text, vis, parent) = hints.single(app.world()).unwrap();
        assert_eq!(
            (text.0.as_str(), *vis),
            ("Pause – Leertaste", Visibility::Inherited)
        );
        assert!(app.world().get::<TopColumn>(parent.0).is_some());
        app.world_mut().resource_mut::<Clockwork>().held = true;
        app.update();
        assert_eq!(open(&mut app), None);
        assert_eq!(state(&mut app), "Aufnahme");
    }

    /// In einer Aufnahme steht unter dem Kompass nur, was der Zeitraffer sagt. Ein Tempo oder
    /// eine Pause hat sie nicht.
    #[test]
    fn hint_in_captures() {
        let mut app = crate::doors::tests::player_app_with(|app| {
            let mut clock = app.world_mut().resource_mut::<Clockwork>();
            (clock.held, clock.paused, clock.scale) = (true, true, TimeScale::X20);
            app.init_resource::<RecentFps>()
                .init_resource::<Panels>()
                .add_systems(Update, update_help.after(settle))
                .add_plugins(crate::act::ActPlugin)
                .add_plugins((crate::post::PostPlugin, crate::lapse::LapsePlugin));
        });
        app.world_mut().insert_resource(ViewMode::FirstPerson);
        for (paused, line, want) in [
            (true, None, None),
            (false, None, None),
            (false, Some("Du wartest"), Some("Du wartest")),
        ] {
            app.world_mut().resource_mut::<Clockwork>().paused = paused;
            app.world_mut().resource_mut::<Resting>().line = line.map(str::to_owned);
            app.update();
            let mut found = app
                .world_mut()
                .query_filtered::<(&Text, &Visibility), With<HintText>>();
            let (text, vis) = found.single(app.world()).unwrap();
            let shown = (*vis != Visibility::Hidden).then_some(text.0.as_str());
            assert_eq!(shown, want);
        }
    }

    /// Was läuft und warum es endete, steht wirklich unter dem Kompass; die Pause geht vor.
    /// Der offene Kasten verdeckt die Werte.
    #[test]
    fn hint_shows_the_lapse() {
        use crate::player::tests::tap;
        let mut app = crate::doors::tests::player_app_with(|app| {
            app.init_resource::<RecentFps>()
                .init_resource::<Panels>()
                .add_systems(
                    Update,
                    (panel_keys, update_help, update_values)
                        .chain()
                        .after(settle),
                )
                .add_plugins(crate::act::ActPlugin)
                .add_plugins((crate::post::PostPlugin, crate::lapse::LapsePlugin));
        });
        fn hint(app: &mut App) -> Option<String> {
            let mut found = app
                .world_mut()
                .query_filtered::<(&Text, &Visibility), With<HintText>>();
            let (text, vis) = found.single(app.world()).unwrap();
            (*vis != Visibility::Hidden).then(|| text.0.clone())
        }
        fn values(app: &mut App) -> bool {
            let mut found = app
                .world_mut()
                .query_filtered::<&Visibility, With<ValuesText>>();
            *found.single(app.world()).unwrap() != Visibility::Hidden
        }
        tap(&mut app, KeyCode::Tab);
        assert_eq!(hint(&mut app), None);
        tap(&mut app, KeyCode::Digit3);
        let waits = "Du wartest\n1 beendet";
        assert_eq!(hint(&mut app).as_deref(), Some(waits));
        tap(&mut app, KeyCode::Space);
        assert_eq!(hint(&mut app).as_deref(), Some("Pause – Leertaste"));
        tap(&mut app, KeyCode::Space);
        assert_eq!(hint(&mut app).as_deref(), Some(waits));
        let radiator = city_sim::object_id("mini", "a_flat_2_radiator");
        let sim = &mut app.world_mut().resource_mut::<Sim>().0;
        assert!(sim.fail_object_for_test(radiator));
        app.update();
        let broken = "Angehalten:\netwas ist kaputt";
        assert_eq!(hint(&mut app).as_deref(), Some(broken));
        tap(&mut app, KeyCode::Tab);
        assert_eq!(hint(&mut app), None, "nur zu Fuß");
        tap(&mut app, KeyCode::Tab);
        tap(&mut app, KeyCode::F7);
        assert!(values(&mut app));
        tap(&mut app, KeyCode::KeyR);
        assert!(!values(&mut app));
        tap(&mut app, KeyCode::KeyR);
        assert!(values(&mut app));
    }

    /// Bilder der App und Festhänger ihrer Simulation kommen im Wertefeld an, sobald
    /// `F7` es öffnet; `H` öffnet die Tastenliste.
    #[test]
    fn panels_open_with_their_keys() {
        use crate::player::tests::{frames, tap};
        let mut app = crate::doors::tests::drawn_app();
        app.init_resource::<RecentFps>()
            .init_resource::<Panels>()
            .add_systems(
                Update,
                (panel_keys, update_help, update_status, update_values).chain(),
            );
        app.world_mut().resource_mut::<Clockwork>().paused = true;
        let values = |app: &mut App| {
            let mut found = app
                .world_mut()
                .query_filtered::<(&Text, &Visibility), With<ValuesText>>();
            let (text, vis) = found.single(app.world()).unwrap();
            (*vis != Visibility::Hidden).then(|| text.0.clone())
        };
        let help = |app: &mut App| {
            let mut found = app.world_mut().query_filtered::<&Text, With<HelpText>>();
            found.single(app.world()).unwrap().0.clone()
        };
        frames(&mut app, 40);
        assert_eq!(values(&mut app), None);
        assert_eq!(
            help(&mut app),
            help_text(ViewMode::Observer, false, false, false)
        );
        tap(&mut app, KeyCode::KeyH);
        assert_eq!(
            help(&mut app),
            help_text(ViewMode::Observer, true, false, false)
        );
        tap(&mut app, KeyCode::Tab);
        assert_eq!(
            help(&mut app),
            help_text(ViewMode::FirstPerson, true, false, false)
        );
        tap(&mut app, KeyCode::KeyH);
        assert_eq!(
            help(&mut app),
            help_text(ViewMode::FirstPerson, false, false, false)
        );
        tap(&mut app, KeyCode::F7);
        let fps = "FPS 60 · 1-%-Tief 60";
        let open = values(&mut app).unwrap();
        assert_eq!(open.lines().next(), Some(fps));
        assert!(!open.contains("Festhänger"), "{open}");

        strand_someone(&mut app);
        app.update();
        let n = app.world().resource::<Sim>().0.nav_stats().stuck();
        let open = values(&mut app).unwrap();
        let start = format!("Festhänger {n} · zuletzt ");
        assert!(open.lines().last().unwrap().starts_with(&start), "{open}");
        let mut states = app.world_mut().query_filtered::<&Text, With<StateText>>();
        let state = &states.single(app.world()).unwrap().0;
        assert!(state.ends_with(&format!("Festhänger {n} (F7)")), "{state}");
        tap(&mut app, KeyCode::F7);
        assert_eq!(values(&mut app), None);

        // Aufnahmen ohne Spieler zeigen die Werte immer, mit Spieler nie.
        app.world_mut().resource_mut::<Clockwork>().held = true;
        app.update();
        let still = values(&mut app).unwrap();
        assert!(
            !still.contains("FPS") && !still.contains("Festhänger"),
            "{still}"
        );
        app.init_resource::<Doing>();
        app.update();
        assert_eq!(values(&mut app), None);
    }

    /// Uhr links, Kompass in der Mitte und Werte rechts überdecken sich auch in
    /// einem schmalen Fenster nicht, mit dem längsten Tempotext und den größten
    /// Zahlen.
    #[test]
    fn top_panels_do_not_overlap() {
        let gap = (NARROW - crate::compass::WIDTH) / 2.0 - MARGIN;
        let mut clock = Clockwork::new(TimeScale::X1);
        let mut widest = 0.0_f32;
        for x1 in crate::args::X1_STEPS {
            clock.compare(x1);
            for paused in [false, true] {
                clock.paused = paused;
                let text = state_text(&clock, Some(&cut(None)), 1_000);
                widest = widest.max(text_width(&text, LABEL_SIZE));
            }
        }
        widest = widest.max(text_width("Mo 00:00", CLOCK_SIZE));
        assert!(widest + 16.0 <= gap, "links {widest} px, Platz {gap} px");
        const { assert!(VALUES_WIDTH <= (NARROW - crate::compass::WIDTH) / 2.0 - MARGIN) };
        // Alles außer den Festhängern steht in einer Zeile.
        let lines = value_lines(&ValueData {
            counters: SceneCounters {
                visible: 100,
                travelling: 100,
                outside: 100,
                full: 100,
            },
            tick: 9_263_280,
            fps: Some((1_440.0, 1_100.0)),
            stuck: None,
        });
        for line in lines {
            let width = text_width(&line, LABEL_SIZE) + 16.0;
            assert!(width <= VALUES_WIDTH, "{line}: {width} px");
        }
    }

    /// Mit `--x1` steht die Stufe unter der Uhr, auch in der Pause, denn auch dort
    /// wirkt die Taste `X`. Ohne `--x1` steht da nur „1×“.
    #[test]
    fn x1_unter_der_uhr() {
        let mut clock = Clockwork::new(TimeScale::X1);
        assert_eq!(state_text(&clock, None, 0), "1×");
        clock.compare(20);
        assert_eq!(state_text(&clock, None, 0), "1× = 1:10, 1,25 m/s");
        clock.next_x1();
        assert_eq!(state_text(&clock, None, 0), "1× = 1:12, 1,5 m/s");
        clock.next_x1();
        assert_eq!(state_text(&clock, None, 0), "1× = 1:15, 1,875 m/s");
        clock.paused = true;
        let paused = "Pause (1× = 1:15, 1,875 m/s)";
        assert_eq!(state_text(&clock, None, 0), paused);
        clock.paused = false;
        clock.scale = TimeScale::X5;
        assert_eq!(state_text(&clock, None, 0), "5×");
    }
}
