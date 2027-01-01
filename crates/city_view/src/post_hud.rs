//! Anzeige des Postfachs (Issue #165, Notiz 0057): rechts der Kasten, unter dem Kompass die
//! Einblendung bei neuer Post, oben links die Zahl der ungelesenen Nachrichten.
//!
//! Die Texte stehen in `post_text`, der Stand in `post`. Der Kasten liegt neben der Bildmitte:
//! Man kann mit offenem Postfach weitergehen und etwas tun. Gezeigt wird er nur zu Fuß.

use bevy::prelude::*;

use crate::act_hud::{BLOCKED, FREE, TEXT_SIZE, show_node};
use crate::aim::shown;
use crate::bridge::{Content, Sim};
use crate::hud::{
    ALARM, ClockText, HudRoot, LABEL_SIZE, Labels, MARGIN, NOTICE, TEXT_BACKGROUND, TOP_COLUMN,
    TopColumn, set_text,
};
use crate::player::ViewMode;
use crate::post::{Post, Toast, arrivals};
use crate::post_text::{
    self, DEFECT_LINES, DETAIL_LINES, Line, MESSAGE_LINES, POST_CHARS, RENT_LINES, TOAST_KEY,
    TOAST_TITLES, Tone,
};

/// Breite des Kastens mit Rand und Abstand seiner Abschnitte (logische Pixel).
pub const POST_WIDTH: f32 = 376.0;
const GAP: f32 = 5.0;
/// Innenrand links und rechts, oben und unten.
const PADDING: Vec2 = Vec2::new(8.0, 4.0);
/// Zeilenhöhe als Vielfaches der Schriftgröße, Bevys Voreinstellung.
const LINE_HEIGHT: f32 = 1.2;
/// Höhe des vollsten Kastens.
pub const POST_HEIGHT: f32 = {
    // Miete, Mängel und Nachrichten mit Überschrift, Einzelheiten, Tasten.
    let lines = RENT_LINES + (1 + DEFECT_LINES) + (1 + MESSAGE_LINES) + DETAIL_LINES + 1;
    LINE_HEIGHT * (TEXT_SIZE + lines as f32 * LABEL_SIZE) + 5.0 * GAP + 2.0 * PADDING.y
};

const _: () = {
    assert!(POST_HEIGHT <= 350.0);
    assert!(POST_CHARS as f32 * 0.602 * LABEL_SIZE <= POST_WIDTH - 2.0 * PADDING.x);
};

#[derive(Component)]
pub struct PostBox;

/// Abschnitt mit farbigen Zeilen.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Rent,
    Defects,
    Messages,
}

/// Zeile eines Abschnitts, von oben gezählt.
#[derive(Component)]
struct PostLine(Section, usize);

#[derive(Component)]
struct DetailText;

#[derive(Component)]
struct KeysText;

/// Tasten zum Tagesrückblick neben der Überschrift, gefüllt von `recap_hud`.
#[derive(Component)]
pub struct RecapKeys;

/// Ungelesene Nachrichten, letzte Zeile der Spalte oben links.
#[derive(Component)]
pub struct UnreadLine;

#[derive(Component)]
pub struct ToastBox;

#[derive(Component)]
struct ToastHeading;

#[derive(Component)]
struct ToastTitle(usize);

/// „P öffnet dein Postfach“.
#[derive(Component)]
struct ToastKey;

pub struct PostHudPlugin;

impl Plugin for PostHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (show_post, show_unread, show_toast).after(arrivals));
    }
}

/// Startup, nach `act_hud::spawn`: alle Knoten, anfangs verborgen.
pub fn spawn(
    mut commands: Commands,
    root: Res<HudRoot>,
    labels: Res<Labels>,
    clock_text: Query<&ChildOf, With<ClockText>>,
    top: Query<Entity, With<TopColumn>>,
) {
    let text = |size: f32, color: Color| {
        (
            Text::new(""),
            TextFont {
                font: labels.font.clone().into(),
                font_size: FontSize::Px(size),
                ..default()
            },
            TextColor(color),
        )
    };
    let small = || text(LABEL_SIZE, FREE);
    commands
        .spawn((
            PostBox,
            Node {
                position_type: PositionType::Absolute,
                right: px(MARGIN),
                top: px(TOP_COLUMN),
                width: px(POST_WIDTH),
                padding: UiRect::axes(px(PADDING.x), px(PADDING.y)),
                flex_direction: FlexDirection::Column,
                row_gap: px(GAP),
                ..default()
            },
            BackgroundColor(TEXT_BACKGROUND),
            // In sehr schmalen Fenstern über den anderen Kästen.
            GlobalZIndex(11),
            Visibility::Hidden,
            ChildOf(root.0),
        ))
        .with_children(|frame| {
            let mut title = text(TEXT_SIZE, Color::WHITE);
            title.0 = Text::new("Postfach");
            let row = Node {
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                ..default()
            };
            frame.spawn(row).with_children(|row| {
                row.spawn(title);
                row.spawn((RecapKeys, text(LABEL_SIZE, BLOCKED), TextLayout::no_wrap()));
            });
            for (section, lines) in [
                (Section::Rent, RENT_LINES),
                (Section::Defects, 1 + DEFECT_LINES),
                (Section::Messages, 1 + MESSAGE_LINES),
            ] {
                let column = Node {
                    flex_direction: FlexDirection::Column,
                    ..default()
                };
                frame.spawn((section, column)).with_children(|column| {
                    for i in 0..lines {
                        column.spawn((PostLine(section, i), small(), TextLayout::no_wrap()));
                    }
                });
            }
            let fixed = Node {
                min_height: px(LINE_HEIGHT * LABEL_SIZE * DETAIL_LINES as f32),
                ..default()
            };
            frame.spawn((DetailText, small(), fixed));
            frame.spawn((KeysText, text(LABEL_SIZE, BLOCKED), TextLayout::no_wrap()));
        });
    for column in &clock_text {
        let line = (UnreadLine, text(LABEL_SIZE, Color::WHITE));
        commands.entity(column.0).with_child(line);
    }
    for top in &top {
        let frame = Node {
            display: Display::None,
            padding: UiRect::axes(px(PADDING.x), px(PADDING.y)),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            ..default()
        };
        commands
            .spawn((
                ToastBox,
                frame,
                BackgroundColor(TEXT_BACKGROUND),
                ChildOf(top),
            ))
            .with_children(|frame| {
                frame.spawn((ToastHeading, text(TEXT_SIZE, Color::WHITE)));
                for i in 0..TOAST_TITLES {
                    frame.spawn((ToastTitle(i), small()));
                }
                let mut key = text(LABEL_SIZE, BLOCKED);
                key.0 = Text::new(TOAST_KEY);
                frame.spawn((ToastKey, key));
            });
    }
}

pub fn color(tone: Tone) -> Color {
    match tone {
        Tone::Dim => BLOCKED,
        Tone::Plain => FREE,
        Tone::Bright => Color::WHITE,
        Tone::Notice => NOTICE,
        Tone::Alarm => ALARM,
    }
}

/// Füllt eine Zeile oder nimmt sie aus der Anzeige.
pub fn show_line(
    line: Option<&Line>,
    (text, tint, node): (&mut Mut<Text>, &mut Mut<TextColor>, &mut Mut<Node>),
) {
    show_node(node, line.is_some());
    if let Some(line) = line {
        set_text(text, line.text.clone());
        tint.set_if_neq(TextColor(color(line.tone)));
    }
}

#[allow(clippy::type_complexity)]
fn show_post(
    (post, mode): (Res<Post>, Res<ViewMode>),
    (sim, content): (Res<Sim>, Res<Content>),
    mut frame: Query<&mut Visibility, With<PostBox>>,
    mut sections: Query<(&Section, &mut Node), Without<PostLine>>,
    mut lines: Query<(&PostLine, &mut Text, &mut TextColor, &mut Node)>,
    mut detail: Query<&mut Text, (With<DetailText>, Without<PostLine>)>,
    mut keys: Query<&mut Text, (With<KeysText>, Without<DetailText>, Without<PostLine>)>,
) {
    let open = post.open && *mode == ViewMode::FirstPerson;
    for mut vis in &mut frame {
        vis.set_if_neq(shown(open));
    }
    if !open {
        return;
    }
    let page = post_text::page(&post.mail(&sim.0), &content.registry);
    let of = |section: Section| match section {
        Section::Rent => &page.rent,
        Section::Defects => &page.defects,
        Section::Messages => &page.messages,
    };
    // Ein leerer Abschnitt ließe sonst seine Lücke stehen.
    for (section, mut node) in &mut sections {
        show_node(&mut node, !of(*section).is_empty());
    }
    for (at, mut text, mut tint, mut node) in &mut lines {
        let line = of(at.0).get(at.1);
        show_line(line, (&mut text, &mut tint, &mut node));
    }
    for mut text in &mut detail {
        set_text(&mut text, page.detail.clone());
    }
    for mut text in &mut keys {
        set_text(&mut text, page.keys.to_owned());
    }
}

fn show_unread(
    (post, mode, sim): (Res<Post>, Res<ViewMode>, Res<Sim>),
    mut lines: Query<(&mut Text, &mut Node), With<UnreadLine>>,
) {
    let on_foot = *mode == ViewMode::FirstPerson;
    let now = post_text::unread_line(post.unread_count(&sim.0), on_foot);
    for (mut text, mut node) in &mut lines {
        show_node(&mut node, !now.is_empty());
        set_text(&mut text, now.clone());
    }
}

#[allow(clippy::type_complexity)]
fn show_toast(
    (toast, mode): (Res<Toast>, Res<ViewMode>),
    mut frame: Query<&mut Node, (With<ToastBox>, Without<ToastTitle>, Without<ToastKey>)>,
    mut heading: Query<&mut Text, (With<ToastHeading>, Without<ToastTitle>)>,
    mut titles: Query<(&ToastTitle, &mut Text, &mut TextColor, &mut Node)>,
    mut key: Query<&mut Node, (With<ToastKey>, Without<ToastTitle>)>,
) {
    for mut node in &mut frame {
        show_node(&mut node, toast.text.is_some());
    }
    let Some(now) = &toast.text else {
        return;
    };
    for mut text in &mut heading {
        set_text(&mut text, now.heading.clone());
    }
    for (at, mut text, mut tint, mut node) in &mut titles {
        let line = now.titles.get(at.0);
        show_line(line, (&mut text, &mut tint, &mut node));
    }
    for mut node in &mut key {
        show_node(&mut node, *mode == ViewMode::FirstPerson);
    }
}

#[cfg(test)]
mod tests;
