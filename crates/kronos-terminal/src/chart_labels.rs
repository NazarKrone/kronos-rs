// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Label placement for the chart: which fib labels fit, and the backing
//! rectangles that keep text readable over lines and bars. Pure maths first.

use eframe::egui::{FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2};

use crate::theme::{BG, FIB, GOLD};

/// Gap between the POC label and the right edge of the plot.
pub const POC_RIGHT_PAD: f32 = 6.0;
/// Gap between the POC label and its line.
const POC_LINE_GAP: f32 = 2.0;
/// Backing rectangle margin: horizontal and vertical.
const BACK_PAD: Vec2 = Vec2::new(3.0, 1.0);

/// Which labels to draw. `ys` holds the line height of each label, `order`
/// the indexes in priority order. A label shows only if it keeps
/// `label_h + gap` from every label already shown. Indexes outside `ys`
/// are ignored; indexes missing from `order` stay hidden.
pub fn place_labels(ys: &[f32], order: &[usize], label_h: f32, gap: f32) -> Vec<bool> {
    let mut shown = vec![false; ys.len()];
    let mut placed: Vec<f32> = Vec::with_capacity(ys.len());
    for &i in order {
        let Some(&y) = ys.get(i) else { continue };
        if shown[i] || !y.is_finite() {
            continue;
        }
        if placed.iter().all(|p| (p - y).abs() >= label_h + gap) {
            shown[i] = true;
            placed.push(y);
        }
    }
    shown
}

/// The rectangle painted in the plot background behind text at `at` (top
/// left of the text) with the given text size.
pub fn backing_rect(at: Pos2, size: Vec2) -> Rect {
    Rect::from_min_size(at - BACK_PAD, size + BACK_PAD * 2.0)
}

/// Text rectangle for the point of control label, right-aligned at the
/// right edge of the price plot. The first of these that fits inside the
/// plot with neither its own line nor the last-price line at `last_y`
/// through its backing: just above the POC line, just below it, above both
/// lines, below both. Of those, the first whose backing meets no rectangle
/// in `avoid` (the fib labels); when every one does, the first one moves
/// left past them. A plot too low for any slot gets the label clamped to
/// its top, over the line. The last-price tag lives on the axis, right of
/// the plot, so the label never reaches it.
pub fn poc_label_rect(
    plot: Rect,
    poc_y: f32,
    size: Vec2,
    last_y: Option<f32>,
    avoid: &[Rect],
) -> Rect {
    let right = plot.right() - POC_RIGHT_PAD;
    let at = |top: f32| Rect::from_min_size(Pos2::new(right - size.x, top), size);
    let lines = [Some(poc_y), last_y];
    let fits = |top: f32| {
        let back = backing_rect(Pos2::new(0.0, top), size);
        let clear = lines
            .iter()
            .flatten()
            .all(|&y| y < back.top() || y > back.bottom());
        top >= plot.top() && top + size.y <= plot.bottom() && clear
    };
    let (hi, lo) = last_y.map_or((poc_y, poc_y), |ly| (poc_y.min(ly), poc_y.max(ly)));
    let slots = [
        poc_y - POC_LINE_GAP - size.y,
        poc_y + POC_LINE_GAP,
        hi - POC_LINE_GAP - size.y,
        lo + POC_LINE_GAP,
    ];
    let clear: Vec<Rect> = slots.into_iter().filter(|&t| fits(t)).map(at).collect();
    if let Some(r) = clear.iter().find(|r| first_hit(**r, avoid).is_none()) {
        return *r;
    }
    match clear.first() {
        Some(r) => shift_left(*r, avoid, plot.left()),
        None => {
            let max_top = (plot.bottom() - size.y).max(plot.top());
            at((poc_y - POC_LINE_GAP - size.y).clamp(plot.top(), max_top))
        }
    }
}

/// The first rectangle in `avoid` whose backing meets the backing of `r`.
fn first_hit(r: Rect, avoid: &[Rect]) -> Option<Rect> {
    let back = backing_rect(r.min, r.size());
    avoid
        .iter()
        .copied()
        .find(|a| back.intersects(backing_rect(a.min, a.size())))
}

/// Moves `r` left until its backing meets none of `avoid`, at most once per
/// rectangle; never past `left` (there the overlap is accepted).
fn shift_left(mut r: Rect, avoid: &[Rect], left: f32) -> Rect {
    for _ in 0..avoid.len() {
        let Some(a) = first_hit(r, avoid) else { break };
        let right = a.left() - BACK_PAD.x * 2.0 - 1.0;
        r = Rect::from_min_size(Pos2::new(right - r.width(), r.top()), r.size());
    }
    let x = r.left().max(left);
    Rect::from_min_size(Pos2::new(x, r.top()), r.size())
}

/// Draws the fib labels that fit (see `place_labels`), right-aligned 6 px
/// inside `right`, each on a backing. Returns the text rectangles drawn.
pub fn draw_fib_labels(
    p: &Painter,
    levels: &[(f32, String)],
    right: f32,
    order: &[usize],
    font: &FontId,
) -> Vec<Rect> {
    let galleys: Vec<_> = levels
        .iter()
        .map(|(_, t)| p.layout_no_wrap(t.clone(), font.clone(), FIB))
        .collect();
    let h = galleys.first().map_or(0.0, |g| g.size().y);
    let ys: Vec<f32> = levels.iter().map(|(y, _)| *y).collect();
    let shown = place_labels(&ys, order, h + 2.0, 2.0);
    let mut drawn = Vec::with_capacity(levels.len());
    for ((y, _), (g, on)) in levels.iter().zip(galleys.into_iter().zip(shown)) {
        if !on {
            continue;
        }
        let at = Pos2::new(right - g.size().x - 6.0, y - g.size().y / 2.0);
        let r = Rect::from_min_size(at, g.size());
        paint_backing(p, r);
        p.galley(at, g, FIB);
        drawn.push(r);
    }
    drawn
}

/// Paint the plot-background backing for a text rectangle.
pub fn paint_backing(p: &Painter, text: Rect) {
    p.rect_filled(backing_rect(text.min, text.size()), 2.0, BG);
}

#[cfg(test)]
#[path = "chart_labels_tests.rs"]
mod tests;

/// The dashed last-price line across the plot at `y`.
pub fn last_price_line(p: &Painter, plot: Rect, y: f32) {
    let ends = [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)];
    let stroke = Stroke::new(1.0, GOLD.gamma_multiply(0.7));
    p.extend(Shape::dashed_line(&ends, stroke, 4.0, 4.0));
}
