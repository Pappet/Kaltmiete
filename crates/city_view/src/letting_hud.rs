//! Anzeige der Vermietung (M5, Notiz 0098): ein Kasten am Platz des Postfachs, so breit wie
//! dieses, damit die Bildmitte frei bleibt. Die Texte stehen in `letting_text`, der Stand in
//! `letting`.

use bevy::prelude::*;

use crate::act_hud::{BLOCKED, FREE, TEXT_SIZE, show_node};
use crate::aim::shown;
use crate::bridge::{BridgeSet, Content, Sim};
use crate::hud::{HudRoot, LABEL_SIZE, Labels, MARGIN, TOP_COLUMN, set_text, text_box};
use crate::letting::Lettings;
use crate::letting_text::{self, APPLICANT_LINES, APPLICANTS, DETAIL_LINES, FLAT_LINES};
use crate::player::ViewMode;
use crate::post_hud::{POST_WIDTH, show_line};

/// Abstand der Abschnitte (logische Pixel).
const GAP: f32 = 5.0;
/// Innenrand links und rechts, oben und unten.
const PADDING: Vec2 = Vec2::new(8.0, 4.0);
/// Zeilenhöhe als Vielfaches der Schriftgröße, Bevys Voreinstellung.
const LINE_HEIGHT: f32 = 1.2;
/// Luft über jedem Bewerber: Seine zwei Zeilen gehören zusammen.
const CARD_GAP: f32 = 2.0;
/// Höhe des vollsten Kastens.
pub const LETTING_HEIGHT: f32 = {
    let lines = FLAT_LINES + APPLICANT_LINES + DETAIL_LINES + 1;
    LINE_HEIGHT * (TEXT_SIZE + lines as f32 * LABEL_SIZE)
        + 4.0 * GAP
        + APPLICANTS as f32 * CARD_GAP
        + 2.0 * PADDING.y
};

// Ab 530 Pixeln Fensterhöhe bleibt darunter Platz für den Bewohner im Blick.
const _: () = assert!(TOP_COLUMN + LETTING_HEIGHT <= 430.0);

#[derive(Component)]
pub struct LettingBox;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Flats,
    Applicants,
    Detail,
}

/// Zeile eines Abschnitts, von oben gezählt.
#[derive(Component)]
struct LettingLine(Section, usize);

#[derive(Component)]
struct KeysText;

pub struct LettingHudPlugin;

impl Plugin for LettingHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, show.after(BridgeSet::Scene));
    }
}

/// Startup, nach `post_hud::spawn`: alle Knoten, anfangs verborgen.
pub fn spawn(mut commands: Commands, root: Res<HudRoot>, labels: Res<Labels>) {
    let text = |size: f32, color: Color| {
        (
            Text::new(""),
            TextFont {
                font: labels.font.clone().into(),
                font_size: FontSize::Px(size),
                ..default()
            },
            TextColor(color),
            TextLayout::no_wrap(),
        )
    };
    commands
        .spawn((
            LettingBox,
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
            text_box(),
            // Wie das Postfach.
            GlobalZIndex(11),
            Visibility::Hidden,
            ChildOf(root.0),
        ))
        .with_children(|frame| {
            let mut title = text(TEXT_SIZE, Color::WHITE);
            title.0 = Text::new("Vermietung");
            frame.spawn(title);
            for (section, lines) in [
                (Section::Flats, FLAT_LINES),
                (Section::Applicants, APPLICANT_LINES),
                (Section::Detail, DETAIL_LINES),
            ] {
                let column = Node {
                    flex_direction: FlexDirection::Column,
                    ..default()
                };
                frame.spawn((section, column)).with_children(|column| {
                    for i in 0..lines {
                        let first = section == Section::Applicants && i % 2 == 1;
                        let node = Node {
                            margin: UiRect::top(px(if first { CARD_GAP } else { 0.0 })),
                            ..default()
                        };
                        column.spawn((LettingLine(section, i), text(LABEL_SIZE, FREE), node));
                    }
                });
            }
            frame.spawn((KeysText, text(LABEL_SIZE, BLOCKED)));
        });
}

#[allow(clippy::type_complexity)]
fn show(
    (lettings, mode): (Res<Lettings>, Res<ViewMode>),
    (sim, content): (Res<Sim>, Res<Content>),
    mut frame: Query<&mut Visibility, With<LettingBox>>,
    mut sections: Query<(&Section, &mut Node), Without<LettingLine>>,
    mut lines: Query<(&LettingLine, &mut Text, &mut TextColor, &mut Node)>,
    mut keys: Query<&mut Text, (With<KeysText>, Without<LettingLine>)>,
) {
    let open = lettings.open && *mode == ViewMode::FirstPerson;
    for mut vis in &mut frame {
        vis.set_if_neq(shown(open));
    }
    if !open {
        return;
    }
    let page = letting_text::page(&lettings.book(&sim.0), &content.registry);
    let of = |section: Section| match section {
        Section::Flats => &page.flats,
        Section::Applicants => &page.applicants,
        Section::Detail => &page.detail,
    };
    // Ein leerer Abschnitt ließe sonst seine Lücke stehen.
    for (section, mut node) in &mut sections {
        show_node(&mut node, !of(*section).is_empty());
    }
    for (at, mut text, mut tint, mut node) in &mut lines {
        let line = of(at.0).get(at.1);
        show_line(line, (&mut text, &mut tint, &mut node));
    }
    for mut text in &mut keys {
        set_text(&mut text, page.keys.to_owned());
    }
}

#[cfg(test)]
mod tests;
