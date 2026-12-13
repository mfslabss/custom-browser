//! Small icons for the chrome's buttons, drawn with lines and shapes instead of text or
//! picture files, so they stay sharp at any display scaling, take their colour from the
//! theme, and add nothing to the download.
//!
//! Each icon is drawn in a square, in coordinates from 0 to 1 that are scaled to the
//! square's size.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Back,
    Forward,
    Reload,
    Plus,
    Close,
    Bookmarks,
    History,
    Theme,
    Limits,
    Usage,
    Downloads,
    Export,
    Passwords,
    Plugins,
}

/// Draw `icon` centred in `rect`, `size` points across, in `color`.
pub fn paint(painter: &Painter, rect: Rect, size: f32, icon: Icon, color: Color32) {
    let area = Rect::from_center_size(rect.center(), vec2(size, size));
    // Lines about a tenth of the icon's size, never thinner than a pixel and a half.
    let width = (size * 0.1).max(1.5);
    let stroke = Stroke::new(width, color);
    let p = |x: f32, y: f32| -> Pos2 {
        pos2(
            area.left() + x * area.width(),
            area.top() + y * area.height(),
        )
    };
    let line = |points: Vec<Pos2>| painter.add(Shape::line(points, stroke));
    let arc = |cx: f32, cy: f32, r: f32, from: f32, to: f32| -> Vec<Pos2> {
        const STEPS: usize = 20;
        (0..=STEPS)
            .map(|i| {
                let a = from + (to - from) * i as f32 / STEPS as f32;
                p(cx + r * a.cos(), cy + r * a.sin())
            })
            .collect()
    };
    use std::f32::consts::PI;
    match icon {
        Icon::Back => {
            line(vec![p(0.82, 0.5), p(0.2, 0.5)]);
            line(vec![p(0.46, 0.22), p(0.18, 0.5), p(0.46, 0.78)]);
        }
        Icon::Forward => {
            line(vec![p(0.18, 0.5), p(0.8, 0.5)]);
            line(vec![p(0.54, 0.22), p(0.82, 0.5), p(0.54, 0.78)]);
        }
        Icon::Reload => {
            // Most of a circle, with an arrow head at its open end.
            line(arc(0.5, 0.52, 0.32, -PI * 0.35, PI * 1.45));
            let tip = p(
                0.5 + 0.32 * (-PI * 0.35).cos(),
                0.52 + 0.32 * (-PI * 0.35).sin(),
            );
            painter.add(Shape::convex_polygon(
                vec![
                    tip + vec2(-0.02, -0.2) * size,
                    tip + vec2(0.17, 0.02) * size,
                    tip + vec2(-0.1, 0.12) * size,
                ],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Plus => {
            line(vec![p(0.5, 0.2), p(0.5, 0.8)]);
            line(vec![p(0.2, 0.5), p(0.8, 0.5)]);
        }
        Icon::Close => {
            line(vec![p(0.25, 0.25), p(0.75, 0.75)]);
            line(vec![p(0.75, 0.25), p(0.25, 0.75)]);
        }
        Icon::Bookmarks => {
            // A ribbon bookmark.
            line(vec![
                p(0.28, 0.14),
                p(0.72, 0.14),
                p(0.72, 0.86),
                p(0.5, 0.66),
                p(0.28, 0.86),
                p(0.28, 0.14),
            ]);
        }
        Icon::History => {
            // A clock.
            painter.circle_stroke(p(0.5, 0.5), 0.36 * size, stroke);
            line(vec![p(0.5, 0.28), p(0.5, 0.5), p(0.66, 0.6)]);
        }
        Icon::Theme => {
            // A painter's palette: a ring with three paint dots.
            painter.circle_stroke(p(0.5, 0.5), 0.36 * size, stroke);
            for (x, y) in [(0.36, 0.38), (0.56, 0.32), (0.66, 0.5)] {
                painter.circle_filled(p(x, y), 0.065 * size, color);
            }
            painter.circle_filled(p(0.42, 0.64), 0.09 * size, color);
        }
        Icon::Limits => {
            // A gauge: half a ring and a needle.
            line(arc(0.5, 0.62, 0.36, PI, 2.0 * PI));
            line(vec![p(0.5, 0.62), p(0.7, 0.4)]);
            painter.circle_filled(p(0.5, 0.62), 0.07 * size, color);
        }
        Icon::Usage => {
            // A small bar chart.
            for (x, top) in [(0.25, 0.55), (0.5, 0.25), (0.75, 0.42)] {
                line(vec![p(x, 0.82), p(x, top)]);
            }
        }
        Icon::Downloads => {
            // An arrow pointing down into a tray.
            line(vec![p(0.5, 0.15), p(0.5, 0.62)]);
            line(vec![p(0.3, 0.44), p(0.5, 0.64), p(0.7, 0.44)]);
            line(vec![p(0.2, 0.62), p(0.2, 0.84), p(0.8, 0.84), p(0.8, 0.62)]);
        }
        Icon::Export => {
            // An arrow leaving a box.
            line(vec![p(0.5, 0.62), p(0.5, 0.14)]);
            line(vec![p(0.3, 0.32), p(0.5, 0.12), p(0.7, 0.32)]);
            line(vec![
                p(0.3, 0.42),
                p(0.2, 0.42),
                p(0.2, 0.86),
                p(0.8, 0.86),
                p(0.8, 0.42),
                p(0.7, 0.42),
            ]);
        }
        Icon::Passwords => {
            // A padlock: a body and a shackle.
            painter.rect_stroke(
                Rect::from_min_max(p(0.22, 0.46), p(0.78, 0.86)),
                size * 0.1,
                stroke,
                egui::StrokeKind::Middle,
            );
            line(arc(0.5, 0.46, 0.2, PI, 2.0 * PI));
            painter.circle_filled(p(0.5, 0.66), 0.06 * size, color);
        }
        Icon::Plugins => {
            // Four rounded squares, like an app grid.
            let s = 0.3 * size;
            for (x, y) in [(0.33, 0.33), (0.67, 0.33), (0.33, 0.67), (0.67, 0.67)] {
                painter.rect_stroke(
                    Rect::from_center_size(p(x, y), vec2(s, s)),
                    s * 0.3,
                    stroke,
                    egui::StrokeKind::Middle,
                );
            }
        }
    }
}
