//! Der Kasten zum Warten und Schlafen (Issue #166): Titel, Zeit und Tasten, am Platz des
//! Postfachs. Beide sind nie zugleich offen. Die Texte stehen in `lapse_text`.

use bevy::prelude::*;

use crate::act_hud::{BLOCKED, FREE, TEXT_SIZE};
use crate::aim::shown;
use crate::bridge::Sim;
use crate::hud::{HudRoot, LABEL_SIZE, Labels, MARGIN, TEXT_BACKGROUND, TOP_COLUMN, set_text};
use crate::lapse::{Resting, settle};
use crate::lapse_text;
use crate::player::ViewMode;

#[derive(Component)]
pub struct LapseBox;

/// Zeile des Kastens.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum LapseLine {
    Title,
    Goal,
    Keys,
}

pub struct LapseHudPlugin;

impl Plugin for LapseHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, show.after(settle));
    }
}

/// Startup, nach `hud::spawn`: der Kasten, anfangs verborgen.
pub fn spawn(mut commands: Commands, root: Res<HudRoot>, labels: Res<Labels>) {
    let line = |line: LapseLine, size: f32, color: Color| {
        (
            line,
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
    commands.spawn((
        LapseBox,
        Node {
            position_type: PositionType::Absolute,
            right: px(MARGIN),
            top: px(TOP_COLUMN),
            padding: UiRect::axes(px(8), px(4)),
            flex_direction: FlexDirection::Column,
            row_gap: px(3),
            ..default()
        },
        BackgroundColor(TEXT_BACKGROUND),
        GlobalZIndex(11),
        Visibility::Hidden,
        ChildOf(root.0),
        children![
            line(LapseLine::Title, TEXT_SIZE, Color::WHITE),
            line(LapseLine::Goal, TEXT_SIZE, FREE),
            line(LapseLine::Keys, LABEL_SIZE, BLOCKED),
        ],
    ));
}

fn show(
    (resting, mode, sim): (Res<Resting>, Res<ViewMode>, Res<Sim>),
    mut frame: Query<&mut Visibility, With<LapseBox>>,
    mut lines: Query<(&LapseLine, &mut Text)>,
) {
    let on_foot = *mode == ViewMode::FirstPerson;
    let page = resting.panel.as_ref().filter(|_| on_foot);
    let page = page.map(|p| lapse_text::page(p, &sim.0));
    for mut vis in &mut frame {
        vis.set_if_neq(shown(page.is_some()));
    }
    let Some(page) = page else {
        return;
    };
    for (line, mut text) in &mut lines {
        let now = match line {
            LapseLine::Title => page.title.to_owned(),
            LapseLine::Goal => page.goal.clone(),
            LapseLine::Keys => page.keys.to_owned(),
        };
        set_text(&mut text, now);
    }
}

#[cfg(test)]
mod tests;
