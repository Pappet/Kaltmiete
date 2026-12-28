//! Der Kasten der Kasse (Issue #169) unter dem Fadenkreuz, am Platz der laufenden
//! Interaktion (`act_hud`), die im Dienst fehlt. Der Balken zeigt die Zeit bis zur Grenze;
//! nach der Höchstdauer wird er gelb. Die Texte stehen in `till_text`.

use bevy::prelude::*;

use crate::act_hud::{BLOCKED, FREE, TEXT_SIZE, set_width, show_node};
use crate::aim::{HINT_GAP, shown};
use crate::bridge::{Clockwork, Sim};
use crate::hud::{HudRoot, LABEL_SIZE, Labels, NOTICE, TEXT_BACKGROUND, set_text};
use crate::player::ViewMode;
use crate::till::{Desk, follow};
use crate::till_text::{self, MOST_LINES};

const BAR: Vec2 = Vec2::new(320.0, 6.0);
const BAR_BACK: Color = Color::srgba(1.0, 1.0, 1.0, 0.25);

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

#[derive(Component)]
struct TimeBar;

#[derive(Component)]
struct TimeFill;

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
            lines.spawn((
                TimeBar,
                Node {
                    width: px(BAR.x),
                    height: px(BAR.y),
                    ..default()
                },
                BackgroundColor(BAR_BACK),
                children![(
                    TimeFill,
                    Node {
                        width: percent(0),
                        height: percent(100),
                        ..default()
                    },
                    BackgroundColor(Color::WHITE),
                )],
            ));
            lines.spawn(line(TillLine::Keys, LABEL_SIZE, FREE));
        });
    });
}

#[allow(clippy::type_complexity)]
fn show(
    (desk, mode, sim, clock): (Res<Desk>, Res<ViewMode>, Res<Sim>, Res<Clockwork>),
    mut frame: Query<&mut Visibility, With<TillBox>>,
    mut lines: Query<(&TillLine, &mut Text, &mut TextColor, &mut Node)>,
    mut bar: Query<&mut Node, (With<TimeBar>, Without<TillLine>, Without<TimeFill>)>,
    mut fill: Query<(&mut Node, &mut BackgroundColor), (With<TimeFill>, Without<TillLine>)>,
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
    let time = desk.open().map(|s| s.time(sim.0.now(), clock.fraction()));
    for mut node in &mut bar {
        show_node(&mut node, time.is_some());
    }
    if let Some((part, late)) = time {
        for (mut node, mut color) in &mut fill {
            set_width(&mut node, percent(100.0 * part));
            color.set_if_neq(BackgroundColor(if late { NOTICE } else { Color::WHITE }));
        }
    }
}

#[cfg(test)]
mod tests;
