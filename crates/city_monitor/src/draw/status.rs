//! Verlauf der Status-Effekte eines Bewohners, auf der Zeitachse der
//! Bedürfnisse.

use crate::{minute_x, x_to_minute};
use city_core::SimTime;
use city_monitor::views::{StatusSeries, interpolate_need};
use city_tools_common::tokens;
use eframe::egui::{self, Color32, CornerRadius, FontId, Rect, Sense, Stroke, pos2, vec2};

/// Ein Streifen je Effekt, 0 bis 100 %, mit der Linie, ab der sich ein Bewohner
/// krankmeldet. `marks` sind Zeitmarken desselben Tages, wie im Gantt.
pub fn show(ui: &mut egui::Ui, series: &[StatusSeries], day: u64, marks: &[(SimTime, Color32)]) {
    let font = FontId::monospace(10.0);
    for effect in series {
        let size = vec2(ui.available_width(), 28.0);
        let (response, painter) = ui.allocate_painter(size, Sense::hover());
        let rect = response.rect;
        painter.rect_filled(rect, CornerRadius::ZERO, tokens::SURFACE_LOWEST);
        let y = |v: f32| rect.bottom() - rect.height() * v.clamp(0.0, 100.0) / 100.0;
        if let Some(from) = effect.sick_from {
            painter.line_segment(
                [pos2(rect.left(), y(from)), pos2(rect.right(), y(from))],
                Stroke::new(1.0, tokens::ERROR.gamma_multiply(0.45)),
            );
        }
        for &(at, color) in marks.iter().filter(|(at, _)| at.day() == day) {
            let minute = (at.tick_of_day() / SimTime::TICKS_PER_MINUTE) as f32;
            let x = minute_x(rect, minute);
            painter.line_segment(
                [pos2(x, rect.top()), pos2(x, rect.bottom())],
                Stroke::new(1.0, color),
            );
        }
        for run in &effect.runs {
            let (Some(first), Some(last)) = (run.first(), run.last()) else {
                continue;
            };
            // Die Fläche hält auch eine kurze Strecke sichtbar.
            let (x0, x1) = (minute_x(rect, first.0), minute_x(rect, last.0));
            painter.rect_filled(
                Rect::from_min_max(pos2(x0, rect.top()), pos2(x1.max(x0 + 2.0), rect.bottom())),
                CornerRadius::ZERO,
                tokens::TERTIARY.gamma_multiply(0.15),
            );
            for pair in run.windows(2) {
                painter.line_segment(
                    [0, 1].map(|i| pos2(minute_x(rect, pair[i].0), y(pair[i].1))),
                    Stroke::new(1.5, tokens::TERTIARY),
                );
            }
        }
        // Beschriftung auf eigener Fläche, damit die Linien sie nicht kreuzen.
        let values = effect.runs.iter().flatten().map(|p| p.1);
        let last = values.clone().next_back().unwrap_or_default();
        let max = values.fold(0.0, f32::max);
        for (text, color, right) in [
            (
                effect.name.to_uppercase(),
                tokens::ON_SURFACE_VARIANT,
                false,
            ),
            (
                format!("ZULETZT {last:.0} %  MAX {max:.0} %"),
                tokens::ON_SURFACE,
                true,
            ),
        ] {
            let galley = painter.layout_no_wrap(text, font.clone(), color);
            let size = galley.size() + vec2(6.0, 2.0);
            let left = if right {
                rect.right() - size.x
            } else {
                rect.left()
            };
            let label = Rect::from_min_size(pos2(left, rect.top()), size);
            painter.rect_filled(label, CornerRadius::ZERO, tokens::SURFACE);
            painter.galley(label.min + vec2(3.0, 1.0), galley, color);
        }
        if let Some(pos) = response.hover_pos() {
            let minute = x_to_minute(rect, pos.x);
            let mut hits = effect.runs.iter();
            let hit = hits.find_map(|run| interpolate_need(run, minute));
            let limit = match effect.sick_from {
                Some(from) => format!("Krankmeldung ab {from:.0} % vor der nächsten Schicht"),
                None => "ohne Krankmeldung".to_owned(),
            };
            let value = match hit {
                Some((m, v)) => {
                    let clock = m.round() as u32;
                    format!("um {:02}:{:02}: {v:.0} %", clock / 60, clock % 60)
                }
                None => "läuft hier nicht".to_owned(),
            };
            response.on_hover_text(format!("{} {value}\n{limit}", effect.name));
        }
        ui.add_space(3.0);
    }
}
