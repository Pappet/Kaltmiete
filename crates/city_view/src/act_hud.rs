//! Anzeige des Spielers (Issues #164, #165, Notiz 0057): unter dem Fadenkreuz das Angebot
//! oder die laufende Interaktion, darüber Meldungen, oben links unter der Uhr Kasse,
//! Getragenes, Bedürfnisse als Balken und Status-Effekte. Das Postfach zeigt `post_hud`.
//!
//! Die Texte stehen in `act_text`. Kritisches fällt durch Farbe und ein „!“ auf, nichts
//! blinkt. Die Kästen meldet [`collect_boxes`], damit keine Namen durch sie schimmern.

use bevy::prelude::*;
use city_sim::scheduler::AgentIndex;
use city_sim::{SimWorld, StatusEffects};

use crate::act::{Doing, Note, Offer};
use crate::act_text::{self, NEEDS, NeedLevel, PURSE_CHARS, Pace};
use crate::aim::{self, AimHint, HINT_GAP, shown};
use crate::bridge::{Clockwork, Content, Sim};
use crate::furniture::FurnitureLabel;
use crate::hud::{
    self, ALARM, AgentLabel, CLOCK_SIZE, ClockText, HELP_HEIGHT, HudBoxes, HudRoot, LABEL_SIZE,
    Labels, MARGIN, NOTICE, TEXT_BACKGROUND, set_text,
};
use crate::player::ViewMode;

/// So viele Zeilen hat das Angebot höchstens, mit den Tasten. Mit dem Namen sind es
/// sechs.
pub const OFFER_LINES: usize = 5;
pub const TEXT_SIZE: f32 = 16.0;
/// Balken (logische Pixel).
const BAR: Vec2 = Vec2::new(240.0, 6.0);
/// Abstand der Meldung über dem Fadenkreuz.
const NOTE_GAP: f32 = 40.0;

const PICKED: Color = Color::WHITE;
pub const FREE: Color = Color::srgb(0.88, 0.88, 0.88);
/// Gesperrt, aber auch vor einer hellen Wand lesbar; die gewählte Zeile ist heller.
pub const BLOCKED: Color = Color::srgb(0.68, 0.68, 0.68);
const BLOCKED_PICKED: Color = Color::srgb(0.78, 0.78, 0.78);
const BAR_BACK: Color = Color::srgba(1.0, 1.0, 1.0, 0.25);
/// Grund eines kritischen Balkens: Ein leerer zeigt sonst keine Farbe. Dunkel, sonst sähe er
/// aus wie ein voller roter.
const BAR_BACK_ALARM: Color = Color::srgba(0.55, 0.08, 0.06, 0.8);

/// Ein Bedürfnis (logische Pixel): Name, Lücke, Balken. Zwei stehen nebeneinander.
const NEED_NAME: f32 = 63.0;
const NEED_GAP: f32 = 6.0;
const NEED_BAR: Vec2 = Vec2::new(48.0, 5.0);
const NEED_WIDTH: f32 = NEED_NAME + NEED_GAP + NEED_BAR.x;
const NEED_COLUMNS: usize = 2;
const NEED_COLUMN_GAP: f32 = 12.0;
const NEEDS_WIDTH: f32 = NEED_COLUMNS as f32 * (NEED_WIDTH + NEED_COLUMN_GAP) - NEED_COLUMN_GAP;

/// Zeile des Angebots, von oben gezählt.
#[derive(Component)]
struct OfferLine(usize);

#[derive(Component)]
struct ProgressBox;

#[derive(Component)]
struct ProgressText;

#[derive(Component)]
struct ProgressBar;

#[derive(Component)]
struct ProgressFill;

/// „F bricht ab“ unter der laufenden Interaktion.
#[derive(Component)]
struct AbortHint;

#[derive(Component)]
struct NoteText;

/// Kasse und Getragenes unter der Uhr.
#[derive(Component)]
struct PlayerLine;

/// Die Bedürfnisse darunter.
#[derive(Component)]
struct NeedsBox;

/// Name eines Bedürfnisses, gezählt wie [`act_text::need_rows`].
#[derive(Component)]
struct NeedName(usize);

#[derive(Component)]
struct NeedBar(usize);

#[derive(Component)]
struct NeedFill(usize);

/// Status-Effekte, unter den Bedürfnissen.
#[derive(Component)]
struct StatusLine;

pub struct ActHudPlugin;

impl Plugin for ActHudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HudBoxes>().add_systems(
            Update,
            (
                (
                    show_offer,
                    show_progress,
                    show_note,
                    show_player_line,
                    show_needs,
                    show_status,
                )
                    .after(crate::act::offer)
                    .after(aim::aim),
                collect_boxes.before(hud::place_labels),
            ),
        );
    }
}

/// Startup (nach `aim::spawn`): alle Knoten, anfangs verborgen.
pub fn spawn(
    mut commands: Commands,
    root: Res<HudRoot>,
    labels: Res<Labels>,
    hint: Query<Entity, With<AimHint>>,
    clock_text: Query<&ChildOf, With<ClockText>>,
) {
    let font = |size: f32| TextFont {
        font: labels.font.clone().into(),
        font_size: FontSize::Px(size),
        ..default()
    };
    for hint in &hint {
        // Linksbündig: Mittig stünden die Zeilen eines Angebots gegeneinander versetzt.
        let mut hint = commands.entity(hint);
        hint.insert(TextLayout::justify(Justify::Left));
        hint.with_children(|lines| {
            for i in 0..OFFER_LINES {
                lines.spawn((
                    OfferLine(i),
                    TextSpan::new(""),
                    font(LABEL_SIZE),
                    TextColor(FREE),
                ));
            }
        });
    }
    // An der Bildmitte verankert: So liegt in keiner Fensterhöhe etwas auf dem Fadenkreuz.
    let row = |top: Val, bottom: Val, margin: UiRect| Node {
        position_type: PositionType::Absolute,
        width: percent(100),
        top,
        bottom,
        margin,
        justify_content: JustifyContent::Center,
        ..default()
    };
    let padded = Node {
        padding: UiRect::axes(px(8), px(4)),
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::Center,
        row_gap: px(3),
        ..default()
    };
    commands
        .spawn((
            row(percent(50), auto(), UiRect::top(px(HINT_GAP))),
            ChildOf(root.0),
        ))
        .with_child((
            ProgressBox,
            padded.clone(),
            BackgroundColor(TEXT_BACKGROUND),
            Visibility::Hidden,
            children![
                (
                    ProgressText,
                    Text::new(""),
                    font(TEXT_SIZE),
                    TextColor(Color::WHITE),
                    TextLayout::justify(Justify::Center),
                ),
                (
                    ProgressBar,
                    Node {
                        width: px(BAR.x),
                        height: px(BAR.y),
                        ..default()
                    },
                    BackgroundColor(BAR_BACK),
                    children![(
                        ProgressFill,
                        Node {
                            width: percent(0),
                            height: percent(100),
                            ..default()
                        },
                        BackgroundColor(Color::WHITE),
                    )],
                ),
                (
                    AbortHint,
                    Text::new(act_text::ABORT_KEY),
                    font(LABEL_SIZE),
                    TextColor(FREE),
                ),
            ],
        ));
    commands
        .spawn((
            row(auto(), percent(50), UiRect::bottom(px(NOTE_GAP))),
            ChildOf(root.0),
        ))
        .with_child((
            NoteText,
            Text::new(""),
            font(TEXT_SIZE),
            TextColor(Color::WHITE),
            TextLayout::justify(Justify::Center),
            padded,
            BackgroundColor(TEXT_BACKGROUND),
            Visibility::Hidden,
        ));
    for column in &clock_text {
        commands.entity(column.0).with_children(|column| {
            column.spawn((PlayerLine, Text::new(""), font(LABEL_SIZE), TextColor(FREE)));
            let grid = Node {
                display: Display::None,
                width: px(NEEDS_WIDTH),
                flex_wrap: FlexWrap::Wrap,
                column_gap: px(NEED_COLUMN_GAP),
                ..default()
            };
            column.spawn((NeedsBox, grid)).with_children(|grid| {
                for i in 0..NEEDS.len() {
                    grid.spawn(need(i, font(LABEL_SIZE)));
                }
            });
            column.spawn((
                StatusLine,
                Text::new(""),
                font(LABEL_SIZE),
                TextColor(NOTICE),
            ));
        });
    }
}

/// Knoten eines Bedürfnisses.
fn need(i: usize, font: TextFont) -> impl Bundle {
    (
        Node {
            width: px(NEED_WIDTH),
            align_items: AlignItems::Center,
            column_gap: px(NEED_GAP),
            ..default()
        },
        children![
            (
                NeedName(i),
                Text::new(""),
                font,
                TextColor(FREE),
                TextLayout::no_wrap(),
                Node {
                    width: px(NEED_NAME),
                    ..default()
                },
            ),
            (
                NeedBar(i),
                Node {
                    width: px(NEED_BAR.x),
                    height: px(NEED_BAR.y),
                    ..default()
                },
                BackgroundColor(BAR_BACK),
                children![(
                    NeedFill(i),
                    Node {
                        width: percent(0),
                        height: percent(100),
                        ..default()
                    },
                    BackgroundColor(FREE),
                )],
            ),
        ],
    )
}

/// Setzt `display` nur bei Änderung, sonst ordnete Bevy die Anzeige in jedem Frame neu.
pub fn show_node(node: &mut Mut<Node>, on: bool) {
    let display = if on { Display::Flex } else { Display::None };
    if node.display != display {
        node.display = display;
    }
}

/// Dasselbe für die Breite.
pub fn set_width(node: &mut Mut<Node>, width: Val) {
    if node.width != width {
        node.width = width;
    }
}

fn show_offer(offer: Res<Offer>, mut lines: Query<(&OfferLine, &mut TextSpan, &mut TextColor)>) {
    if !offer.is_changed() {
        return;
    }
    let keys = act_text::keys_line(&offer.rows, offer.selected());
    for (line, mut span, mut color) in &mut lines {
        let picked = offer.selected() == Some(line.0);
        let (text, tint) = match offer.rows.get(line.0) {
            Some(row) => (
                format!("\n{}", act_text::row_line(row, picked)),
                match (row.blocked.is_some(), picked) {
                    (false, true) => PICKED,
                    (false, false) => FREE,
                    (true, true) => BLOCKED_PICKED,
                    (true, false) => BLOCKED,
                },
            ),
            None if line.0 == offer.rows.len() && !keys.is_empty() => (format!("\n{keys}"), FREE),
            None => (String::new(), FREE),
        };
        if span.0 != text {
            span.0 = text;
        }
        color.set_if_neq(TextColor(tint));
    }
}

#[allow(clippy::type_complexity)]
fn show_progress(
    doing: Res<Doing>,
    (sim, clock, content, mode): (Res<Sim>, Res<Clockwork>, Res<Content>, Res<ViewMode>),
    mut frame: Query<&mut Visibility, With<ProgressBox>>,
    mut text: Query<&mut Text, With<ProgressText>>,
    mut bar: Query<&mut Node, (With<ProgressBar>, Without<ProgressFill>)>,
    mut fill: Query<&mut Node, With<ProgressFill>>,
    mut hint: Query<&mut Node, (With<AbortHint>, Without<ProgressBar>, Without<ProgressFill>)>,
) {
    for mut vis in &mut frame {
        // Im Dienst an der Kasse steht dort deren Kasten (`till_hud`).
        vis.set_if_neq(shown(doing.task.is_some() && sim.0.player_till().is_none()));
    }
    let Some(task) = &doing.task else {
        return;
    };
    let walking = *mode == ViewMode::FirstPerson;
    let pace = Pace {
        now: sim.0.now(),
        fraction: clock.fraction(),
        ticks_per_second: clock.ticks_per_second(),
        counts_looking: walking && !clock.paused && clock.scale == city_core::TimeScale::X1,
    };
    let (now, part) = act_text::progress(task, pace, &content.registry);
    for mut text in &mut text {
        set_text(&mut text, now.clone());
    }
    for mut node in &mut bar {
        show_node(&mut node, part.is_some());
    }
    for mut node in &mut fill {
        set_width(&mut node, percent(100.0 * part.unwrap_or(0.0)));
    }
    // Im Beobachter folgt `F` einem Bewohner.
    for mut node in &mut hint {
        show_node(&mut node, walking);
    }
}

fn show_note(note: Res<Note>, mut texts: Query<(&mut Text, &mut Visibility), With<NoteText>>) {
    for (mut text, mut vis) in &mut texts {
        if !note.text.is_empty() {
            set_text(&mut text, note.text.clone());
        }
        vis.set_if_neq(shown(!note.text.is_empty()));
    }
}

/// Kasse und Getragenes. Fehlt, wenn es den Spieler nicht mehr gibt.
fn show_player_line(
    sim: Res<Sim>,
    content: Res<Content>,
    mut texts: Query<(&mut Text, &mut Node), With<PlayerLine>>,
) {
    let now = sim.0.player_funds().map_or(String::new(), |funds| {
        act_text::purse(funds, &sim.0.player_carried(), &content.registry)
    });
    for (mut text, mut node) in &mut texts {
        show_node(&mut node, !now.is_empty());
        set_text(&mut text, now.clone());
    }
}

/// Farben eines Bedürfnisses: Name, Balken, Grund des Balkens.
fn need_colors(level: NeedLevel) -> [Color; 3] {
    match level {
        NeedLevel::Fine => [FREE, FREE, BAR_BACK],
        NeedLevel::Low => [FREE, NOTICE, BAR_BACK],
        NeedLevel::Critical => [ALARM, ALARM, BAR_BACK_ALARM],
    }
}

/// Die Bedürfnisse. Sie sinken mit jedem Tick; angefasst wird ein Balken erst beim nächsten
/// ganzen Prozent, denn jede neue Breite ordnet die Anzeige neu.
#[allow(clippy::type_complexity)]
fn show_needs(
    sim: Res<Sim>,
    content: Res<Content>,
    mut boxes: Query<&mut Node, (With<NeedsBox>, Without<NeedFill>)>,
    mut names: Query<(&NeedName, &mut Text, &mut TextColor)>,
    mut bars: Query<(&NeedBar, &mut BackgroundColor), Without<NeedFill>>,
    mut fills: Query<(&NeedFill, &mut Node, &mut BackgroundColor)>,
) {
    let needs = sim.0.player_needs();
    for mut node in &mut boxes {
        show_node(&mut node, needs.is_some());
    }
    let Some(needs) = needs else {
        return;
    };
    let rows = act_text::need_rows(&needs, &sim.0, &content.registry);
    let row = |i: usize| rows.get(i).map(|r| (r, need_colors(r.level)));
    for (name, mut text, mut color) in &mut names {
        if let Some((row, [tint, ..])) = row(name.0) {
            set_text(&mut text, row.label());
            color.set_if_neq(TextColor(tint));
        }
    }
    for (bar, mut color) in &mut bars {
        if let Some((_, [.., back])) = row(bar.0) {
            color.set_if_neq(BackgroundColor(back));
        }
    }
    for (fill, mut node, mut color) in &mut fills {
        if let Some((row, [_, tint, _])) = row(fill.0) {
            set_width(&mut node, percent(row.fill()));
            color.set_if_neq(BackgroundColor(tint));
        }
    }
}

/// Laufende Status-Effekte des Spielers: ID und Restdauer in Ticks. Dafür hat die Simulation
/// noch keine eigene Abfrage, deshalb hier der direkte Blick auf die Komponente.
pub fn player_status(sim: &SimWorld) -> Vec<(String, u64)> {
    let world = sim.world();
    let entity = sim
        .player()
        .and_then(|id| world.resource::<AgentIndex>().0.get(&id));
    let effects = entity.and_then(|&e| world.get::<StatusEffects>(e));
    let active = effects.into_iter().flat_map(|e| &e.active);
    active.map(|(id, a)| (id.clone(), a.remaining)).collect()
}

fn show_status(
    sim: Res<Sim>,
    content: Res<Content>,
    mut texts: Query<(&mut Text, &mut Node), With<StatusLine>>,
) {
    let now = act_text::status(&player_status(&sim.0), &content.registry);
    for (mut text, mut node) in &mut texts {
        show_node(&mut node, !now.is_empty());
        set_text(&mut text, now.clone());
    }
}

/// Merkt sich die Rechtecke aller sichtbaren Kästen für die Beschriftungen. Sie gelten für
/// den letzten Frame, das Layout dieses Frames folgt erst nach `Update`.
#[allow(clippy::type_complexity)]
pub fn collect_boxes(
    nodes: Query<
        (
            &ComputedNode,
            &UiGlobalTransform,
            &InheritedVisibility,
            &BackgroundColor,
        ),
        (Without<AgentLabel>, Without<FurnitureLabel>),
    >,
    mut boxes: ResMut<HudBoxes>,
) {
    boxes.0.clear();
    for (node, at, visible, color) in &nodes {
        if visible.get() && color.0 == TEXT_BACKGROUND && !node.is_empty() {
            let scale = node.inverse_scale_factor();
            let rect = Rect::from_center_size(at.translation * scale, node.size() * scale);
            boxes.0.push(rect);
        }
    }
}

/// Links ist bis zum Kompass eines 800 Pixel breiten Fensters Platz für die Zeilen und die
/// Balken.
const _: () = {
    let free = (800.0 - crate::compass::WIDTH) / 2.0 - MARGIN - 16.0;
    assert!(PURSE_CHARS as f32 * 0.602 * LABEL_SIZE <= free && NEEDS_WIDTH <= free);
};

/// Die offene Tastenliste beginnt auch in einem 530 Pixel hohen Fenster unter der Spalte
/// oben links: Uhr, zwei Zeilen zum Autopilot, Tempo, Kasse, drei Zeilen Getragenes, die
/// Bedürfnisse, zwei Status-Effekte und die ungelesenen Nachrichten (`post_hud`). Die
/// Zeilenhöhe ist das 1,2-Fache der Schrift.
const _: () = {
    let lines = 2 + 1 + 1 + 3 + NEEDS.len().div_ceil(NEED_COLUMNS) + 2 + 1;
    let column = 1.2 * (CLOCK_SIZE + lines as f32 * LABEL_SIZE) + 8.0;
    assert!(MARGIN + column + HELP_HEIGHT <= 530.0);
};

#[cfg(test)]
mod tests;
