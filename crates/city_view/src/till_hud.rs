//! Der Kasten der Kasse (Issue #169) unter dem Fadenkreuz, am Platz der laufenden
//! Interaktion (`act_hud`), die im Dienst fehlt. Die Texte stehen in `till_text`.

use bevy::prelude::*;

use crate::act_hud::{BLOCKED, FREE, TEXT_SIZE, show_node};
use crate::aim::{HINT_GAP, shown};
use crate::hud::{HudRoot, LABEL_SIZE, Labels, TEXT_BACKGROUND, set_text};
use crate::player::ViewMode;
use crate::till::{Desk, follow};
use crate::till_text::{self, MOST_LINES};

#[derive(Component)]
pub struct TillBox;

/// Textzeile des Kastens.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum TillLine {
    Good(usize),
    Sums,
    Pieces,
    Keys,
}

pub struct TillHudPlugin;

impl Plugin for TillHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, show.after(follow));
    }
}

/// Startup, nach `hud::spawn`: der Kasten, anfangs verborgen.
pub fn spawn(mut commands: Commands, root: Res<HudRoot>, labels: Res<Labels>) {
    let line = |line: TillLine, size: f32, color: Color| {
        (
            line,
            Text::new(""),
            TextFont {
                font: labels.font.clone().into(),
                font_size: FontSize::Px(size),
                ..default()
            },
            TextColor(color),
            TextLayout::justify(Justify::Center),
            Node::default(),
        )
    };
    let row = Node {
        position_type: PositionType::Absolute,
        width: percent(100),
        top: percent(50),
        margin: UiRect::top(px(HINT_GAP)),
        justify_content: JustifyContent::Center,
        ..default()
    };
    let frame = Node {
        padding: UiRect::axes(px(12), px(6)),
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::Center,
        row_gap: px(4),
        ..default()
    };
    commands.spawn((row, ChildOf(root.0))).with_children(|row| {
        let mut frame = row.spawn((
            TillBox,
            frame,
            BackgroundColor(TEXT_BACKGROUND),
            Visibility::Hidden,
        ));
        frame.with_children(|lines| {
            for i in 0..MOST_LINES {
                lines.spawn(line(TillLine::Good(i), TEXT_SIZE, FREE));
            }
            lines.spawn(line(TillLine::Sums, TEXT_SIZE, Color::WHITE));
            lines.spawn(line(TillLine::Pieces, TEXT_SIZE, FREE));
            lines.spawn(line(TillLine::Keys, LABEL_SIZE, FREE));
        });
    });
}

fn show(
    (desk, mode): (Res<Desk>, Res<ViewMode>),
    mut frame: Query<&mut Visibility, With<TillBox>>,
    mut lines: Query<(&TillLine, &mut Text, &mut TextColor, &mut Node)>,
) {
    let on_foot = *mode == ViewMode::FirstPerson;
    let page = till_text::page(&desk).filter(|_| on_foot);
    for mut vis in &mut frame {
        vis.set_if_neq(shown(page.is_some()));
    }
    let Some(page) = page else {
        return;
    };
    for (line, mut text, mut color, mut node) in &mut lines {
        let now = match *line {
            TillLine::Good(i) => {
                let good = page.goods.get(i);
                let scanned = good.is_some_and(|(_, scanned)| *scanned);
                color.set_if_neq(TextColor(if scanned { Color::WHITE } else { BLOCKED }));
                good.map(|(text, _)| text.clone()).unwrap_or_default()
            }
            TillLine::Sums => page.sums.clone(),
            TillLine::Pieces => page.pieces.clone(),
            TillLine::Keys => page.keys.clone(),
        };
        show_node(&mut node, !now.is_empty());
        set_text(&mut text, now);
    }
}

#[cfg(test)]
mod tests;
