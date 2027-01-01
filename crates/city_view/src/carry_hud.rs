//! Die offene Tasche als Liste, unten rechts (Issue #177 Teil B, Notiz 0089). Was mit dem
//! gewählten Gegenstand geht, steht wie jedes Angebot unter dem Fadenkreuz (`act_hud`).

use bevy::prelude::*;
use city_sim::CarryCapacity;
use city_sim::scheduler::AgentIndex;

use crate::act_hud::{BLOCKED, FREE, TEXT_SIZE, show_node};
use crate::act_text;
use crate::aim::shown;
use crate::bridge::{Content, Sim};
use crate::carry::{self, Bag};
use crate::hud::{HudRoot, LABEL_SIZE, Labels, MARGIN, TEXT_BACKGROUND, set_text};
use crate::player::ViewMode;

/// Mehr Zeilen hat die Liste nicht; was darüber geht, zählt die letzte. Hände und Tasche fassen
/// acht kleine Stücke, dazu kommt Portionsware.
pub const LINES: usize = 10;

#[derive(Component)]
pub struct BagBox;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum BagLine {
    Title,
    Item(usize),
    Keys,
}

pub struct CarryHudPlugin;

impl Plugin for CarryHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, show.after(crate::act::offer));
    }
}

/// Startup, nach `hud::spawn`: der Kasten, anfangs verborgen.
pub fn spawn(mut commands: Commands, root: Res<HudRoot>, labels: Res<Labels>) {
    let line = |line: BagLine, size: f32, color: Color| {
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
            Node::default(),
        )
    };
    commands
        .spawn((
            BagBox,
            Node {
                position_type: PositionType::Absolute,
                right: px(MARGIN),
                bottom: px(MARGIN),
                padding: UiRect::axes(px(8), px(4)),
                flex_direction: FlexDirection::Column,
                row_gap: px(2),
                ..default()
            },
            BackgroundColor(TEXT_BACKGROUND),
            Visibility::Hidden,
            ChildOf(root.0),
        ))
        .with_children(|lines| {
            lines.spawn(line(BagLine::Title, TEXT_SIZE, Color::WHITE));
            for i in 0..LINES {
                lines.spawn(line(BagLine::Item(i), LABEL_SIZE, FREE));
            }
            lines.spawn(line(BagLine::Keys, LABEL_SIZE, BLOCKED));
        });
}

fn show(
    (bag, mode, sim, content): (Res<Bag>, Res<ViewMode>, Res<Sim>, Res<Content>),
    mut frame: Query<&mut Visibility, With<BagBox>>,
    mut lines: Query<(&BagLine, &mut Text, &mut TextColor, &mut Node)>,
) {
    let open = bag.open && *mode == ViewMode::FirstPerson;
    for mut vis in &mut frame {
        vis.set_if_neq(shown(open));
    }
    if !open {
        return;
    }
    let world = sim.0.world();
    let player = sim.0.player();
    let entity = player.and_then(|id| world.resource::<AgentIndex>().0.get(&id));
    let room = entity.map_or(0, |&e| CarryCapacity::of(world, e).bag_volume);
    let all = carry::carried(&sim.0);
    let chosen = bag.chosen(&sim.0).map(|held| held.id);
    let page = act_text::bag(&all, chosen, room, LINES, &content.registry);
    for (line, mut text, mut color, mut node) in &mut lines {
        let now = match *line {
            BagLine::Title => page.title.clone(),
            BagLine::Keys => page.keys.to_owned(),
            BagLine::Item(i) => {
                let row = page.rows.get(i);
                let picked = row.is_some_and(|(_, picked)| *picked);
                color.set_if_neq(TextColor(if picked { Color::WHITE } else { FREE }));
                row.map(|(text, _)| text.clone()).unwrap_or_default()
            }
        };
        show_node(&mut node, !now.is_empty());
        set_text(&mut text, now);
    }
}
