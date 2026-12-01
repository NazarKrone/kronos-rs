// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Line icons drawn with the painter (egui ships no icon font). Each icon fits a
//! square rect and is stroked at 1.4 px in one color.

use eframe::egui::{
    Color32, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
};

use crate::nodes::Category;
use crate::theme::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Builder,
    Folder,
    Candles,
    Bars,
    Sliders,
    Info,
    Play,
    Download,
    Upload,
    Share,
    Save,
    Close,
    Search,
    ChevronDown,
    ChevronRight,
    Plus,
    Minus,
    Fit,
    Pulse,
    Target,
    Branch,
    Shield,
    Columns,
    LineUp,
    LineDown,
    Grid,
    List,
}

pub fn for_category(c: Category) -> Icon {
    match c {
        Category::Signal => Icon::Pulse,
        Category::Data => Icon::Target,
        Category::Filter => Icon::Sliders,
        Category::Logic => Icon::Branch,
        Category::Risk => Icon::Shield,
        Category::Action => Icon::Columns,
    }
}

pub fn paint(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = Stroke::new(1.4, color);
    let r = rect.shrink(rect.width() * 0.12);
    let (w, h) = (r.width(), r.height());
    let at = |x: f32, y: f32| Pos2::new(r.left() + x * w, r.top() + y * h);
    let line = |pts: Vec<Pos2>| {
        p.add(Shape::line(pts, s));
    };
    let boxed = |a: Pos2, b: Pos2, radius: f32| {
        p.rect_stroke(Rect::from_two_pos(a, b), radius, s, StrokeKind::Middle);
    };
    match icon {
        Icon::Builder => {
            boxed(at(0.0, 0.05), at(0.4, 0.45), 1.5);
            boxed(at(0.0, 0.6), at(0.4, 1.0), 1.5);
            boxed(at(0.6, 0.6), at(1.0, 1.0), 1.5);
            boxed(at(0.6, 0.0), at(1.0, 0.4), 1.5);
        }
        Icon::Folder => line(vec![
            at(0.0, 0.15),
            at(0.38, 0.15),
            at(0.5, 0.3),
            at(1.0, 0.3),
            at(1.0, 0.9),
            at(0.0, 0.9),
            at(0.0, 0.15),
        ]),
        Icon::Candles => {
            for (x, top, bot, a, b) in [
                (0.18, 0.05, 0.75, 0.2, 0.6),
                (0.5, 0.25, 0.95, 0.35, 0.8),
                (0.82, 0.0, 0.6, 0.1, 0.45),
            ] {
                line(vec![at(x, top), at(x, bot)]);
                p.rect_filled(
                    Rect::from_two_pos(at(x - 0.1, a), at(x + 0.1, b)),
                    1.0,
                    color,
                );
            }
        }
        Icon::Bars => {
            line(vec![at(0.0, 1.0), at(1.0, 1.0)]);
            for (x, top) in [(0.15, 0.55), (0.42, 0.2), (0.69, 0.4), (0.92, 0.05)] {
                line(vec![at(x, 0.95), at(x, top)]);
            }
        }
        Icon::Sliders => {
            for (y, knob) in [(0.2, 0.7), (0.5, 0.3), (0.8, 0.6)] {
                line(vec![at(0.0, y), at(1.0, y)]);
                p.circle_filled(at(knob, y), w * 0.1, color);
            }
        }
        Icon::Info => {
            p.circle_stroke(r.center(), w * 0.5, s);
            line(vec![at(0.5, 0.45), at(0.5, 0.76)]);
            p.circle_filled(at(0.5, 0.28), 1.0, color);
        }
        Icon::Play => {
            p.add(Shape::convex_polygon(
                vec![at(0.2, 0.05), at(0.95, 0.5), at(0.2, 0.95)],
                Color32::TRANSPARENT,
                s,
            ));
        }
        Icon::Download | Icon::Upload => {
            line(vec![at(0.0, 0.7), at(0.0, 1.0), at(1.0, 1.0), at(1.0, 0.7)]);
            line(vec![at(0.5, 0.0), at(0.5, 0.72)]);
            if icon == Icon::Download {
                line(vec![at(0.25, 0.48), at(0.5, 0.72), at(0.75, 0.48)]);
            } else {
                line(vec![at(0.25, 0.24), at(0.5, 0.0), at(0.75, 0.24)]);
            }
        }
        Icon::Share => {
            // An open box with an arrow leaving it upward.
            line(vec![
                at(0.3, 0.3),
                at(0.0, 0.3),
                at(0.0, 1.0),
                at(1.0, 1.0),
                at(1.0, 0.3),
                at(0.7, 0.3),
            ]);
            line(vec![at(0.5, 0.7), at(0.5, 0.0)]);
            line(vec![at(0.27, 0.24), at(0.5, 0.0), at(0.73, 0.24)]);
        }
        Icon::Save => {
            line(vec![
                at(0.0, 0.0),
                at(0.78, 0.0),
                at(1.0, 0.22),
                at(1.0, 1.0),
                at(0.0, 1.0),
                at(0.0, 0.0),
            ]);
            boxed(at(0.22, 0.0), at(0.7, 0.3), 0.0);
            boxed(at(0.22, 0.58), at(0.78, 1.0), 0.0);
        }
        Icon::Close => {
            line(vec![at(0.1, 0.1), at(0.9, 0.9)]);
            line(vec![at(0.9, 0.1), at(0.1, 0.9)]);
        }
        Icon::Search => {
            p.circle_stroke(at(0.42, 0.42), w * 0.36, s);
            line(vec![at(0.7, 0.7), at(1.0, 1.0)]);
        }
        Icon::ChevronDown => line(vec![at(0.15, 0.35), at(0.5, 0.7), at(0.85, 0.35)]),
        Icon::ChevronRight => line(vec![at(0.35, 0.15), at(0.7, 0.5), at(0.35, 0.85)]),
        Icon::Plus => {
            line(vec![at(0.5, 0.1), at(0.5, 0.9)]);
            line(vec![at(0.1, 0.5), at(0.9, 0.5)]);
        }
        Icon::Minus => line(vec![at(0.1, 0.5), at(0.9, 0.5)]),
        Icon::Fit => {
            for (a, b, c) in [
                (at(0.0, 0.3), at(0.0, 0.0), at(0.3, 0.0)),
                (at(0.7, 0.0), at(1.0, 0.0), at(1.0, 0.3)),
                (at(1.0, 0.7), at(1.0, 1.0), at(0.7, 1.0)),
                (at(0.3, 1.0), at(0.0, 1.0), at(0.0, 0.7)),
            ] {
                line(vec![a, b, c]);
            }
        }
        Icon::Pulse => line(vec![
            at(0.0, 0.55),
            at(0.25, 0.55),
            at(0.4, 0.1),
            at(0.6, 0.9),
            at(0.75, 0.55),
            at(1.0, 0.55),
        ]),
        Icon::Target => {
            p.circle_stroke(r.center(), w * 0.5, s);
            p.circle_stroke(r.center(), w * 0.22, s);
        }
        Icon::Branch => {
            line(vec![at(0.2, 0.0), at(0.2, 1.0)]);
            line(vec![at(0.2, 0.55), at(0.5, 0.55), at(0.8, 0.25)]);
            p.circle_filled(at(0.8, 0.25), w * 0.1, color);
        }
        Icon::Shield => line(vec![
            at(0.5, 0.0),
            at(0.95, 0.15),
            at(0.9, 0.6),
            at(0.5, 1.0),
            at(0.1, 0.6),
            at(0.05, 0.15),
            at(0.5, 0.0),
        ]),
        Icon::LineUp => line(vec![
            at(0.0, 0.85),
            at(0.35, 0.5),
            at(0.6, 0.65),
            at(1.0, 0.15),
        ]),
        Icon::LineDown => line(vec![
            at(0.0, 0.15),
            at(0.35, 0.5),
            at(0.6, 0.35),
            at(1.0, 0.85),
        ]),
        Icon::Grid => {
            boxed(at(0.0, 0.0), at(1.0, 1.0), 1.0);
            line(vec![at(0.0, 0.5), at(1.0, 0.5)]);
            line(vec![at(0.5, 0.0), at(0.5, 1.0)]);
        }
        Icon::List => {
            for y in [0.15, 0.5, 0.85] {
                p.circle_filled(at(0.05, y), 1.1, color);
                line(vec![at(0.25, y), at(1.0, y)]);
            }
        }
        Icon::Columns => {
            boxed(at(0.0, 0.05), at(1.0, 0.95), 1.5);
            line(vec![at(0.5, 0.05), at(0.5, 0.95)]);
        }
    }
}

/// A square icon button. Lit when `on`; hover brightens it.
pub fn button(ui: &mut Ui, icon: Icon, size: f32, on: bool, tip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let hovered = resp.hovered();
    if on {
        ui.painter().rect_filled(rect, 6.0, gold_dim());
    } else if hovered {
        ui.painter().rect_filled(rect, 6.0, RAISED);
    }
    let color = if on {
        GOLD
    } else if hovered {
        TEXT
    } else {
        MUTED
    };
    paint(ui.painter(), rect.shrink(size * 0.27), icon, color);
    resp.on_hover_text(tip)
}
