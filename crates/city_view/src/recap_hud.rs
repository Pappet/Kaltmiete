//! Seite des Tagesrückblicks (Notiz 0062): deckt das ganze Bild, damit nichts daneben
//! ablenkt. Die Texte stehen in `recap_text`, der Stand in `recap`.

use bevy::prelude::*;

use crate::act_hud::{BLOCKED, FREE, TEXT_SIZE};
use crate::aim::shown;
use crate::bridge::{Clockwork, Content, Sim};
use crate::hud::{HudRoot, Labels, set_text};
use crate::player::ViewMode;
use crate::post_hud::{RecapKeys, show_line};
use crate::post_text::Line;
use crate::recap::{self, Review};
use crate::recap_text::{self, EVENT_LINES, MONEY_LINES, OUTLOOK_LINES, RECAP_CHARS, post_keys};

pub const BACKGROUND: Color = Color::srgb(0.05, 0.05, 0.08);
pub const TITLE_SIZE: f32 = 28.0;
const BALANCE_SIZE: f32 = 22.0;
pub const LINE_HEIGHT: f32 = 1.2;
pub const GAP: f32 = 18.0;
/// Breite eines Zeichens der Schrift Hack je Pixel Schriftgröße.
pub const CHAR: f32 = 0.602;
const WIDTH: f32 = RECAP_CHARS as f32 * CHAR * TEXT_SIZE + 4.0;

/// Höhe der vollsten Seite (logische Pixel).
const HEIGHT: f32 = {
    let lines = 2 + MONEY_LINES + (1 + EVENT_LINES) + (1 + OUTLOOK_LINES) + 1;
    LINE_HEIGHT * (TITLE_SIZE + BALANCE_SIZE + lines as f32 * TEXT_SIZE) + 5.0 * GAP
};
// Auch im Fenster mit 1280 × 720 ganz zu sehen.
const _: () = assert!(HEIGHT <= 690.0 && WIDTH <= 600.0);

#[derive(Component)]
pub struct RecapPage;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum Single {
    Span,
    Balance,
    Change,
    OutlookTitle,
    Close,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Money,
    Events,
    Outlook,
}

/// Zeile eines Abschnitts, von oben gezählt.
#[derive(Component)]
struct RecapLine(Section, usize);

pub struct RecapHudPlugin;

impl Plugin for RecapHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (show_page, show_keys).after(recap::arrivals));
    }
}

/// Startup, nach `hud::spawn`: alle Knoten, anfangs verborgen.
pub fn spawn(mut commands: Commands, root: Res<HudRoot>, labels: Res<Labels>) {
    let text = |content: &str, size: f32, color: Color| {
        (
            Text::new(content),
            TextFont {
                font: labels.font.clone().into(),
                font_size: FontSize::Px(size),
                ..default()
            },
            TextColor(color),
            TextLayout::no_wrap(),
        )
    };
    let column = |gap: f32| Node {
        flex_direction: FlexDirection::Column,
        row_gap: px(gap),
        ..default()
    };
    commands
        .spawn((
            RecapPage,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(BACKGROUND),
            // Über allem anderen, auch über dem Postfach, aus dem sie kommt.
            GlobalZIndex(20),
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
                    top.spawn(text("Rückblick", TITLE_SIZE, Color::WHITE));
                    top.spawn((Single::Span, text("", TEXT_SIZE, BLOCKED)));
                });
                page.spawn(column(0.0)).with_children(|money| {
                    money.spawn((Single::Balance, text("", BALANCE_SIZE, Color::WHITE)));
                    money.spawn((Single::Change, text("", TEXT_SIZE, FREE)));
                });
                for (section, heading, lines) in [
                    (Section::Money, "", MONEY_LINES),
                    (Section::Events, recap_text::EVENTS, EVENT_LINES),
                    (Section::Outlook, recap_text::OUTLOOK, OUTLOOK_LINES),
                ] {
                    page.spawn(column(0.0)).with_children(|part| {
                        let title = text(heading, TEXT_SIZE, BLOCKED);
                        match section {
                            Section::Money => {}
                            Section::Events => _ = part.spawn(title),
                            Section::Outlook => _ = part.spawn((Single::OutlookTitle, title)),
                        }
                        for i in 0..lines {
                            part.spawn((RecapLine(section, i), text("", TEXT_SIZE, FREE)));
                        }
                    });
                }
                page.spawn((Single::Close, text("", TEXT_SIZE, BLOCKED)));
            });
        });
}

/// Offen und zu Fuß; Aufnahmen von außen zeigen sie nicht.
fn show_page(
    (review, mode, clock): (Res<Review>, Res<ViewMode>, Res<Clockwork>),
    (sim, content): (Res<Sim>, Res<Content>),
    mut frame: Query<&mut Visibility, With<RecapPage>>,
    mut singles: Query<(&Single, &mut Text), Without<RecapLine>>,
    mut lines: Query<(&RecapLine, &mut Text, &mut TextColor, &mut Node)>,
) {
    let data = recap::data(&sim.0);
    let data = data.filter(|_| review.open && *mode == ViewMode::FirstPerson);
    for mut vis in &mut frame {
        vis.set_if_neq(shown(data.is_some()));
    }
    let Some(data) = data else {
        return;
    };
    let page = recap_text::page(&data, &content.registry);
    for (single, mut text) in &mut singles {
        let now = match single {
            Single::Span => page.span.clone(),
            Single::Balance => page.balance.clone(),
            Single::Change => page.change.clone(),
            Single::OutlookTitle => page.outlook_title.clone(),
            // Erst, wenn es stimmt. Eine Aufnahme zeigt sie immer.
            Single::Close if review.unlocked() || clock.held => recap_text::CLOSE.to_owned(),
            Single::Close => String::new(),
        };
        set_text(&mut text, now);
    }
    for (at, mut text, mut tint, mut node) in &mut lines {
        let section: &[Line] = match at.0 {
            Section::Money => &page.money,
            Section::Events => &page.events,
            Section::Outlook => &page.outlook,
        };
        show_line(section.get(at.1), (&mut text, &mut tint, &mut node));
    }
}

/// Neben der Überschrift des Postfachs. In Aufnahmen nicht: Dort gibt es keine Tasten, und
/// bestehende Serien bleiben, wie sie sind.
fn show_keys(
    (review, sim, clock): (Res<Review>, Res<Sim>, Res<Clockwork>),
    mut lines: Query<&mut Text, With<RecapKeys>>,
) {
    let any = !clock.held && recap::data(&sim.0).is_some();
    let now = post_keys(any, review.auto);
    for mut text in &mut lines {
        set_text(&mut text, now.to_owned());
    }
}

#[cfg(test)]
mod tests;
