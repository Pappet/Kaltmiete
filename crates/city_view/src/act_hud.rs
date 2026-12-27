//! Anzeige zum Handeln des Spielers (Issue #164): das Angebot unter dem Fadenkreuz, die
//! laufende Interaktion mit Balken, Meldungen und oben links Kasse und Bedürfnisse.
//!
//! Die Texte stehen in `act_text`. [`PlayerLine`] ist ein Platzhalter für das HUD aus
//! Issue #165.

use bevy::prelude::*;

use crate::act::{Doing, Note, Offer};
use crate::act_text::{self, PURSE_CHARS, Pace};
use crate::aim::{self, AimHint, HINT_GAP, shown};
use crate::bridge::{Clockwork, Content, Sim};
use crate::furniture::FurnitureLabel;
use crate::hud::{
    self, AgentLabel, ClockText, HudBoxes, HudRoot, LABEL_SIZE, Labels, TEXT_BACKGROUND,
};
use crate::player::ViewMode;

/// So viele Zeilen hat das Angebot höchstens, mit den Tasten. Mit dem Namen sind es
/// sechs.
pub const OFFER_LINES: usize = 5;
const TEXT_SIZE: f32 = 16.0;
/// Balken (logische Pixel).
const BAR: Vec2 = Vec2::new(240.0, 6.0);
/// Abstand der Meldung über dem Fadenkreuz.
const NOTE_GAP: f32 = 40.0;

const PICKED: Color = Color::WHITE;
const FREE: Color = Color::srgb(0.88, 0.88, 0.88);
/// Gesperrt, aber auch vor einer hellen Wand lesbar; die gewählte Zeile ist heller.
const BLOCKED: Color = Color::srgb(0.68, 0.68, 0.68);
const BLOCKED_PICKED: Color = Color::srgb(0.78, 0.78, 0.78);
const BAR_BACK: Color = Color::srgba(1.0, 1.0, 1.0, 0.25);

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

/// Kasse, Getragenes und Bedürfnisse unter der Uhr.
#[derive(Component)]
struct PlayerLine;

pub struct ActHudPlugin;

impl Plugin for ActHudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HudBoxes>().add_systems(
            Update,
            (
                (show_offer, show_progress, show_note, show_player_line)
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
        commands.entity(column.0).with_child((
            PlayerLine,
            Text::new(""),
            font(LABEL_SIZE),
            TextColor(FREE),
        ));
    }
}

fn set(text: &mut String, now: &str) {
    if text != now {
        now.clone_into(text);
    }
}

fn show_offer(offer: Res<Offer>, mut lines: Query<(&OfferLine, &mut TextSpan, &mut TextColor)>) {
    if !offer.is_changed() {
        return;
    }
    let keys = act_text::keys_line(&offer.rows);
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
        set(&mut span.0, &text);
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
        vis.set_if_neq(shown(doing.task.is_some()));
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
        set(&mut text.0, &now);
    }
    let display = |on| if on { Display::Flex } else { Display::None };
    for mut node in &mut bar {
        node.display = display(part.is_some());
    }
    for mut node in &mut fill {
        node.width = percent(100.0 * part.unwrap_or(0.0));
    }
    // Im Beobachter folgt `F` einem Bewohner.
    for mut node in &mut hint {
        node.display = display(walking);
    }
}

fn show_note(note: Res<Note>, mut texts: Query<(&mut Text, &mut Visibility), With<NoteText>>) {
    for (mut text, mut vis) in &mut texts {
        if !note.text.is_empty() {
            set(&mut text.0, &note.text);
        }
        vis.set_if_neq(shown(!note.text.is_empty()));
    }
}

/// Bleibt leer, wenn es den Spieler nicht mehr gibt.
fn show_player_line(
    sim: Res<Sim>,
    content: Res<Content>,
    mut texts: Query<&mut Text, With<PlayerLine>>,
) {
    let found = sim.0.player_funds().zip(sim.0.player_needs());
    let now = found.map_or(String::new(), |(funds, needs)| {
        act_text::purse(funds, &sim.0.player_carried(), &needs, &content.registry)
    });
    for mut text in &mut texts {
        set(&mut text.0, &now);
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

/// Links ist bis zum Kompass eines 800 Pixel breiten Fensters Platz für die Zeilen.
const _: () = assert!(
    PURSE_CHARS as f32 * 0.602 * LABEL_SIZE + 16.0
        <= (800.0 - crate::compass::WIDTH) / 2.0 - crate::hud::MARGIN
);

#[cfg(test)]
mod tests;
