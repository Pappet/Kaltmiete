//! Kompass oben in der Mitte: ein Streifen mit den acht Himmelsrichtungen, darunter die
//! Blickrichtung in Worten und Grad, in beiden Ansichten und in Aufnahmen.
//!
//! Norden ist −Z wie in `city_graybox::lit::Facing`; die Grad zählen im
//! Uhrzeigersinn, Osten ist 90°. Von der Hauptstraße aus liegen die Häuser A bis C
//! im Norden, Bäckerei und Kiosk im Süden.

use bevy::prelude::*;

use crate::camera::FlyCam;
use crate::hud::{ALARM, HudRoot, LABEL_SIZE, Labels, MARGIN, NOTICE, TEXT_BACKGROUND};

/// Breite des Streifens (logische Pixel).
pub const WIDTH: f32 = 240.0;
const HEIGHT: f32 = 20.0;
/// So viel vom Rundblick zeigt der Streifen (Grad).
const SPAN: f32 = 180.0;
/// Platz eines Namens, mittig über seiner Richtung (Pixel).
const NAME_WIDTH: f32 = 30.0;
/// So breit ist ein Name mit zwei Zeichen höchstens (Pixel).
const NAME_INK: f32 = 17.0;
/// Striche alle so viele Grad, außer wo ein Name steht.
const TICK_DEG: u16 = 15;

const NAMES: [&str; 8] = ["N", "NO", "O", "SO", "S", "SW", "W", "NW"];

/// Zeichen auf dem Streifen bei dieser Richtung (Grad).
#[derive(Component, Clone, Copy, Debug)]
struct Mark {
    deg: f32,
    width: f32,
}

#[derive(Component)]
struct HeadingText;

/// Blickrichtung einer Kamera in Grad, 0 bis unter 360. Die Neigung zählt
/// nicht.
fn heading(tf: &Transform) -> f32 {
    let (yaw, _, _) = tf.rotation.to_euler(EulerRot::YXZ);
    let deg = (-yaw.to_degrees()).rem_euclid(360.0);
    // `rem_euclid` rundet knapp unter null auf 360.
    if deg >= 360.0 { 0.0 } else { deg }
}

/// Name der nächsten der acht Richtungen.
fn name(deg: f32) -> &'static str {
    NAMES[(deg / 45.0).round() as usize % NAMES.len()]
}

/// „NO 43°“.
fn heading_text(deg: f32) -> String {
    format!("{} {}°", name(deg), deg.round() as u16 % 360)
}

/// Mitte eines Zeichens auf dem Streifen (Pixel von links); `None`, wenn es nicht ganz darauf
/// passt: Ein halbes „NO“ läse sich als „O“.
fn place(mark: Mark, heading: f32) -> Option<f32> {
    let off = (mark.deg - heading + 180.0).rem_euclid(360.0) - 180.0;
    let x = (0.5 + off / SPAN) * WIDTH;
    let half = mark.width.min(NAME_INK) / 2.0;
    (x >= half && x <= WIDTH - half).then_some(x)
}

pub struct CompassPlugin;

impl Plugin for CompassPlugin {
    fn build(&self, app: &mut App) {
        // Nach allem, was die Kamera in `Update` führt, und vor dem UI-Layout.
        app.add_systems(PostUpdate, turn.before(bevy::ui::UiSystems::Layout));
    }
}

/// Startup, nach `hud::spawn`.
pub fn spawn(mut commands: Commands, root: Res<HudRoot>, labels: Res<Labels>) {
    let text = |size: f32| TextFont {
        font: labels.font.clone().into(),
        font_size: FontSize::Px(size),
        ..default()
    };
    let bar = |left: f32, top: f32, width: f32, height: f32, color: Color| {
        (
            Node {
                position_type: PositionType::Absolute,
                left: px(left),
                top: px(top),
                width: px(width),
                height: px(height),
                ..default()
            },
            BackgroundColor(color),
        )
    };
    // Über der ganzen Breite zentriert.
    let row = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                top: px(MARGIN),
                justify_content: JustifyContent::Center,
                ..default()
            },
            ChildOf(root.0),
        ))
        .id();
    let frame = commands
        .spawn((
            Name::new("Kompass"),
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                padding: UiRect::axes(px(0), px(4)),
                ..default()
            },
            BackgroundColor(TEXT_BACKGROUND),
            GlobalZIndex(10),
            ChildOf(row),
        ))
        .id();
    let strip = commands
        .spawn((
            Node {
                width: px(WIDTH),
                height: px(HEIGHT),
                overflow: Overflow::clip(),
                ..default()
            },
            ChildOf(frame),
        ))
        .id();
    for deg in (0..360).step_by(usize::from(TICK_DEG)) {
        let mark = |width| Mark {
            deg: deg as f32,
            width,
        };
        if deg % 45 != 0 {
            let grey = Color::srgb(0.75, 0.75, 0.75);
            commands.spawn((mark(1.0), bar(0.0, 7.0, 1.0, 6.0, grey), ChildOf(strip)));
            continue;
        }
        // Norden fällt auf, die vier Hauptrichtungen sind heller als die übrigen.
        let color = match deg {
            0 => ALARM,
            _ if deg % 90 == 0 => Color::WHITE,
            _ => Color::srgb(0.85, 0.85, 0.85),
        };
        commands.spawn((
            mark(NAME_WIDTH),
            Text::new(NAMES[deg / 45]),
            text(LABEL_SIZE),
            TextColor(color),
            TextLayout::justify(Justify::Center),
            Node {
                position_type: PositionType::Absolute,
                top: px(2),
                width: px(NAME_WIDTH),
                ..default()
            },
            ChildOf(strip),
        ));
    }
    // Die Marke der Blickrichtung, unter dem Streifen.
    commands.spawn((
        bar(WIDTH / 2.0 - 1.0, HEIGHT - 4.0, 2.0, 4.0, NOTICE),
        ChildOf(strip),
    ));
    commands.spawn((
        HeadingText,
        Text::new(""),
        text(LABEL_SIZE),
        TextColor(NOTICE),
        ChildOf(frame),
    ));
}

/// Dreht den Streifen mit der Kamera.
fn turn(
    cams: Query<&Transform, With<FlyCam>>,
    mut marks: Query<(&Mark, &mut Node, &mut Visibility)>,
    mut texts: Query<&mut Text, With<HeadingText>>,
    mut last: Local<Option<f32>>,
) {
    let Ok(cam) = cams.single() else {
        return;
    };
    let heading = heading(cam);
    // Ohne Drehung rechnet Bevy das Layout nicht neu.
    if marks.is_empty() || last.replace(heading) == Some(heading) {
        return;
    }
    for (mark, mut node, mut vis) in &mut marks {
        let Some(x) = place(*mark, heading) else {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        };
        node.left = px(x - mark.width / 2.0);
        vis.set_if_neq(Visibility::Inherited);
    }
    let now = heading_text(heading);
    for mut text in &mut texts {
        if text.0 != now {
            text.0.clone_from(&now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::CamPoint;
    use city_graybox::lit::Facing;

    fn looking(dir: [i32; 3]) -> f32 {
        let dir = Vec3::from(dir.map(|v| v as f32));
        heading(&CamPoint::looking(Vec3::ZERO, dir).transform())
    }

    /// Der Kompass nennt dieselben Richtungen wie die Graubox.
    #[test]
    fn richtungen_wie_die_graubox() {
        for (facing, want) in [
            (Facing::North, "N 0°"),
            (Facing::East, "O 90°"),
            (Facing::South, "S 180°"),
            (Facing::West, "W 270°"),
        ] {
            assert_eq!(heading_text(looking(facing.normal())), want);
        }
        assert_eq!(heading_text(looking([1, 0, -1])), "NO 45°");
        // Neigen ändert nichts.
        assert_eq!(heading_text(looking([-1, -3, 1])), "SW 225°");
    }

    #[test]
    fn knapp_vor_norden_ist_norden() {
        assert_eq!(heading_text(359.7), "N 0°");
        assert_eq!(heading_text(337.0), "NW 337°");
        assert_eq!(heading_text(338.0), "N 338°");
        let tiny = Transform::from_rotation(Quat::from_rotation_y(1e-9));
        assert!((0.0..360.0).contains(&heading(&tiny)));
    }

    /// Rechts vom Blick steht rechts, auch über Norden hinweg; hinten ist nichts.
    #[test]
    fn streifen_dreht_mit() {
        let at = |deg, heading| {
            place(
                Mark {
                    deg,
                    width: NAME_WIDTH,
                },
                heading,
            )
        };
        assert_eq!(at(90.0, 90.0), Some(WIDTH / 2.0));
        assert_eq!(at(45.0, 0.0), Some(WIDTH * 0.75));
        assert_eq!(at(0.0, 315.0), Some(WIDTH * 0.75));
        assert_eq!(at(315.0, 0.0), Some(WIDTH * 0.25));
        assert_eq!(at(180.0, 0.0), None);
        // Am Rand steht ein Name ganz oder gar nicht.
        assert_eq!(at(45.0, 135.0), None);
        assert_eq!(at(225.0, 135.0), None);
        assert!(at(45.0, 127.0).is_some());
    }
}
