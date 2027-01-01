//! Seite des Menüs (Notiz 0074): deckt das ganze Bild wie der Tagesrückblick. Die Texte
//! stehen in `menu_text`, der Stand in `menu`.

use bevy::prelude::*;

use crate::act_hud::{BLOCKED, FREE, TEXT_SIZE};
use crate::aim::shown;
use crate::hud::{CHAR_WIDTH, HudRoot, Labels, set_text};
use crate::menu::Menu;
use crate::menu_text::{self, MENU_CHARS, MENU_LINES, MESSAGE_CHARS};
use crate::post_hud::{color, show_line};
use crate::recap_hud::{BACKGROUND, GAP, LINE_HEIGHT, TITLE_SIZE};

const WIDTH: f32 = MENU_CHARS as f32 * CHAR_WIDTH * TEXT_SIZE + 4.0;
/// Zeilen der längsten Meldung, mit einer Zeile Luft für den Umbruch an Wörtern.
const MESSAGE_LINES: usize = MESSAGE_CHARS / MENU_CHARS + 1;
/// Höhe der vollsten Seite: Überschrift, bis zu zwei Zeilen darunter, Mitte, Meldung, Tasten.
const HEIGHT: f32 = {
    let lines = 2 + MENU_LINES + MESSAGE_LINES + 1;
    LINE_HEIGHT * (TITLE_SIZE + lines as f32 * TEXT_SIZE) + 3.0 * GAP
};
// Auch im Fenster mit 1280 × 720 ganz zu sehen.
const _: () = assert!(HEIGHT <= 690.0 && WIDTH <= 610.0);

#[derive(Component)]
pub struct MenuPage;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Title,
    About,
    Message,
    Keys,
}

/// Zeile der Mitte, von oben gezählt.
#[derive(Component)]
struct MenuLine(usize);

pub struct MenuHudPlugin;

impl Plugin for MenuHudPlugin {
    fn build(&self, app: &mut App) {
        // Nach allem, was die Seite in diesem Bild noch ändert.
        app.add_systems(Update, show.after(crate::bridge::BridgeSet::Scene));
    }
}

/// Startup, nach `hud::spawn`: alle Knoten, anfangs verborgen.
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
        )
    };
    let column = |gap: f32| Node {
        flex_direction: FlexDirection::Column,
        row_gap: px(gap),
        ..default()
    };
    commands
        .spawn((
            MenuPage,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(BACKGROUND),
            // Über allem, auch über dem Tagesrückblick.
            GlobalZIndex(30),
            Visibility::Hidden,
            ChildOf(root.0),
        ))
        .with_children(|screen| {
            let width = Node {
                width: px(WIDTH),
                ..column(GAP)
            };
            screen.spawn(width).with_children(|page| {
                page.spawn(column(0.0)).with_children(|top| {
                    top.spawn((Part::Title, text(TITLE_SIZE, Color::WHITE)));
                    top.spawn((Part::About, text(TEXT_SIZE, BLOCKED)));
                });
                page.spawn(column(0.0)).with_children(|list| {
                    for i in 0..MENU_LINES {
                        let row = (MenuLine(i), text(TEXT_SIZE, FREE), TextLayout::no_wrap());
                        list.spawn(row);
                    }
                });
                // Immer gleich hoch, sonst rückte die Seite mit jeder Meldung.
                let fixed = Node {
                    min_height: px(LINE_HEIGHT * TEXT_SIZE * 2.0),
                    ..default()
                };
                page.spawn((Part::Message, text(TEXT_SIZE, FREE), fixed));
                page.spawn((Part::Keys, text(TEXT_SIZE, BLOCKED)));
            });
        });
}

fn show(
    menu: Res<Menu>,
    mut frame: Query<&mut Visibility, With<MenuPage>>,
    mut parts: Query<(&Part, &mut Text, &mut TextColor), Without<MenuLine>>,
    mut lines: Query<(&MenuLine, &mut Text, &mut TextColor, &mut Node)>,
) {
    for mut vis in &mut frame {
        vis.set_if_neq(shown(menu.page.is_some()));
    }
    if menu.page.is_none() {
        return;
    }
    let page = menu_text::text(&menu);
    for (part, mut text, mut tint) in &mut parts {
        let now = match part {
            Part::Title => page.title.to_owned(),
            Part::About => page.about.clone(),
            Part::Message => {
                tint.set_if_neq(TextColor(color(page.message.tone)));
                page.message.text.clone()
            }
            Part::Keys => page.keys.to_owned(),
        };
        set_text(&mut text, now);
    }
    for (at, mut text, mut tint, mut node) in &mut lines {
        show_line(page.lines.get(at.0), (&mut text, &mut tint, &mut node));
    }
}
