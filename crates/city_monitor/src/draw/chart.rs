//! Temperaturverlauf eines Raums über den Spieltag.

use super::buildings::{level_color, level_name};
use city_monitor::buildings::{TempChart, TempLevel};
use city_tools_common::tokens;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Shape, Stroke, pos2, vec2,
};

const HEIGHT: f32 = 132.0;
/// Rand links für die Grad, rechts für die Namen der Linien, unten für die
/// Stunden.
const LEFT: f32 = 46.0;
const RIGHT: f32 = 76.0;
const BOTTOM: f32 = 14.0;

/// Kurve des Raums in der Farbe ihrer Stufe, gestrichelt die
/// Außentemperatur, dazu Hilfslinien an den beiden Schwellen.
pub fn temperature(ui: &mut egui::Ui, chart: &TempChart, room: &str) {
    let size = vec2(ui.available_width(), HEIGHT);
    let (response, painter) = ui.allocate_painter(size, Sense::hover());
    let rect = response.rect;
    painter.rect_filled(rect, CornerRadius::ZERO, tokens::SURFACE_LOWEST);
    let plot = Rect::from_min_max(
        rect.min + vec2(LEFT, 6.0),
        rect.max - vec2(RIGHT, BOTTOM + 2.0),
    );
    let (low, high) = chart.range;
    let x = |minute: f32| plot.left() + plot.width() * minute / 1440.0;
    let y = |temp: f32| plot.bottom() - plot.height() * (temp - low) / (high - low);
    let font = FontId::monospace(10.0);
    let label = |at: Pos2, align: Align2, text: String, color: Color32| {
        painter.text(at, align, text, font.clone(), color);
    };

    for hour in (0..=24_u8).step_by(3) {
        label(
            pos2(x(f32::from(hour) * 60.0), rect.bottom() - 1.0),
            Align2::CENTER_BOTTOM,
            format!("{hour:02}"),
            tokens::ON_SURFACE_VARIANT,
        );
    }
    for temp in [low, high] {
        label(
            pos2(plot.left() - 6.0, y(temp)),
            Align2::RIGHT_CENTER,
            format!("{temp:.0} °C"),
            tokens::ON_SURFACE_VARIANT,
        );
    }
    // Die Schwellen liegen dicht: eine Beschriftung oberhalb, eine unterhalb
    // ihrer Linie.
    for (temp, level, align, shift) in [
        (chart.cool, TempLevel::Cool, Align2::RIGHT_BOTTOM, 4.0),
        (chart.cold, TempLevel::Cold, Align2::RIGHT_TOP, -4.0),
    ] {
        let color = level_color(level);
        painter.line_segment(
            [pos2(plot.left(), y(temp)), pos2(plot.right(), y(temp))],
            Stroke::new(1.0, color.gamma_multiply(0.45)),
        );
        label(
            pos2(plot.left() - 6.0, y(temp) + shift),
            align,
            format!("{temp:.0} °C"),
            color,
        );
    }

    let Some(last) = chart.points.last() else {
        label(
            plot.center(),
            Align2::CENTER_CENTER,
            "an diesem Tag nichts aufgezeichnet".into(),
            tokens::ON_SURFACE_VARIANT,
        );
        return;
    };
    let outside: Vec<Pos2> = chart
        .points
        .iter()
        .map(|p| pos2(x(p.minute), y(p.outside)))
        .collect();
    painter.extend(Shape::dashed_line(
        &outside,
        Stroke::new(1.5, tokens::ON_SURFACE_VARIANT),
        5.0,
        3.0,
    ));
    for pair in chart.points.windows(2) {
        painter.line_segment(
            [0, 1].map(|i| pos2(x(pair[i].minute), y(pair[i].temp))),
            Stroke::new(2.0, level_color(pair[1].level)),
        );
    }
    let end = pos2(x(last.minute), y(last.temp));
    painter.circle_filled(end, 4.0, level_color(last.level));
    // Namen am Ende der Linien; liegen die Enden dicht, rücken sie auseinander.
    let outside_end = pos2(x(last.minute), y(last.outside));
    let gap = ((12.0 - (outside_end.y - end.y).abs()) / 2.0).max(0.0);
    let up = if end.y <= outside_end.y { -gap } else { gap };
    label(
        end + vec2(8.0, up),
        Align2::LEFT_CENTER,
        format!("Raum {:.1}", last.temp),
        tokens::ON_SURFACE,
    );
    label(
        outside_end + vec2(8.0, -up),
        Align2::LEFT_CENTER,
        format!("außen {:.1}", last.outside),
        tokens::ON_SURFACE_VARIANT,
    );

    let Some(pointer) = response.hover_pos() else {
        return;
    };
    let minute = (pointer.x - plot.left()) / plot.width() * 1440.0;
    if let Some(point) = chart.nearest(minute) {
        painter.line_segment(
            [
                pos2(x(point.minute), plot.top()),
                pos2(x(point.minute), plot.bottom()),
            ],
            Stroke::new(1.0, tokens::ON_SURFACE_VARIANT),
        );
        painter.circle_filled(
            pos2(x(point.minute), y(point.temp)),
            3.5,
            tokens::ON_SURFACE,
        );
        let clock = point.minute as u32;
        response.on_hover_text_at_pointer(format!(
            "{:02}:{:02}  {room} {:.1} °C ({})  außen {:.1} °C",
            clock / 60,
            clock % 60,
            point.temp,
            level_name(point.level),
            point.outside
        ));
    }
}
