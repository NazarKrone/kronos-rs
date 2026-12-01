// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Layout maths and painters of the Options page: the two strike charts (gamma
//! and delta exposure) and the net drift chart. The layout helpers are pure, so
//! the geometry is tested without a window.

use eframe::egui::{
    self, Align2, Color32, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2,
};
use kronos_options::{DriftPoint, StrikeRow};

use crate::results::CELL;
use crate::theme::{DIM, GOLD, GREEN, LINE, MUTED, RED, SIGNAL, TEXT};

/// Strikes farther than this fraction of spot are left off the strike charts.
pub const WINDOW_FRACTION: f64 = 0.25;
/// Share of a slot left empty on each side of its bars.
const BAR_INSET: f32 = 0.15;
/// Smallest space between two strike labels, px.
const LABEL_GAP: f32 = 8.0;
const AXIS_FONT: f32 = 10.5;
/// Space between a marker line and its label, px.
const MARKER_LABEL_GAP: f32 = 4.0;
const MS_PER_DAY: i64 = 86_400_000;

/// One strike of a chart: the call value and the put value in USD.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub strike: f64,
    pub call: f64,
    pub put: f64,
}

/// Where zero sits and how many px one USD takes, the same above and below.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarScale {
    pub zero_y: f32,
    pub px_per_usd: f64,
    /// Call value of largest size, USD (shown at the top of the axis).
    pub top_usd: f64,
    /// Put value of largest size, USD (shown at the bottom of the axis).
    pub bottom_usd: f64,
}

/// The two bars of one slot; `None` draws nothing.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Bars {
    pub call: Option<Rect>,
    pub put: Option<Rect>,
}

/// Call and put GEX of a row, USD per 1% move.
pub fn gex_pair(r: &StrikeRow) -> (f64, f64) {
    (r.call_gex_usd_per_1pct, r.put_gex_usd_per_1pct)
}

/// Call and put DEX of a row, USD.
pub fn dex_pair(r: &StrikeRow) -> (f64, f64) {
    (r.call_dex_usd, r.put_dex_usd)
}

/// The rows within `WINDOW_FRACTION` of spot as slots, in the rows' order.
/// Empty when spot is not a price above zero.
pub fn window(rows: &[StrikeRow], spot: f64, pick: fn(&StrikeRow) -> (f64, f64)) -> Vec<Slot> {
    if !(spot.is_finite() && spot > 0.0) {
        return Vec::new();
    }
    rows.iter()
        .filter(|r| (r.strike - spot).abs() <= WINDOW_FRACTION * spot)
        .map(|r| {
            let (call, put) = pick(r);
            Slot {
                strike: r.strike,
                call,
                put,
            }
        })
        .collect()
}

/// Largest size of the finite values and the signed value that has it.
fn largest(values: impl Iterator<Item = f64>) -> (f64, f64) {
    values
        .filter(|v| v.is_finite())
        .fold(
            (0.0, 0.0),
            |(m, s), v| if v.abs() > m { (v.abs(), v) } else { (m, s) },
        )
}

/// Calls take the space above zero, puts below, in proportion to the largest
/// of each, so one USD is the same height on both sides.
pub fn bar_scale(slots: &[Slot], plot: Rect) -> BarScale {
    let (max_call, top_usd) = largest(slots.iter().map(|s| s.call));
    let (max_put, bottom_usd) = largest(slots.iter().map(|s| s.put));
    let total = max_call + max_put;
    if !(total.is_finite() && total > 0.0) {
        return BarScale {
            zero_y: plot.center().y,
            px_per_usd: 0.0,
            top_usd,
            bottom_usd,
        };
    }
    let px_per_usd = f64::from(plot.height().max(0.0)) / total;
    BarScale {
        zero_y: plot.top() + (max_call * px_per_usd) as f32,
        px_per_usd,
        top_usd,
        bottom_usd,
    }
}

/// The column of slot `i` of `n`.
pub fn slot_rect(i: usize, n: usize, plot: Rect) -> Rect {
    let w = plot.width() / n.max(1) as f32;
    let left = plot.left() + i as f32 * w;
    Rect::from_min_max(pos2(left, plot.top()), pos2(left + w, plot.bottom()))
}

/// Bars of every slot: calls up from zero, puts down, by size.
pub fn bars(slots: &[Slot], plot: Rect) -> Vec<Bars> {
    let s = bar_scale(slots, plot);
    let n = slots.len();
    let height = |v: f64| {
        let h = v.abs() * s.px_per_usd;
        if h.is_finite() { h as f32 } else { 0.0 }
    };
    slots
        .iter()
        .enumerate()
        .map(|(i, slot)| {
            let col = slot_rect(i, n, plot);
            let inset = col.width() * BAR_INSET;
            let (l, r) = (col.left() + inset, col.right() - inset);
            let (hc, hp) = (height(slot.call), height(slot.put));
            Bars {
                call: (hc > 0.0 && r > l)
                    .then(|| Rect::from_min_max(pos2(l, s.zero_y - hc), pos2(r, s.zero_y))),
                put: (hp > 0.0 && r > l)
                    .then(|| Rect::from_min_max(pos2(l, s.zero_y), pos2(r, s.zero_y + hp))),
            }
        })
        .collect()
}

/// X of a price on the strike axis, by linear interpolation between the
/// centres of the strikes around it. `None` outside the strikes shown.
/// The slots must be in ascending strike order.
pub fn marker_x(slots: &[Slot], price: f64, plot: Rect) -> Option<f32> {
    if !price.is_finite() {
        return None;
    }
    let n = slots.len();
    let centre = |i: usize| slot_rect(i, n, plot).center().x;
    if let Some(i) = slots.iter().position(|s| s.strike == price) {
        return Some(centre(i));
    }
    slots
        .windows(2)
        .position(|w| w[0].strike < price && price < w[1].strike)
        .map(|i| {
            let (a, b) = (slots[i].strike, slots[i + 1].strike);
            let f = ((price - a) / (b - a)) as f32;
            centre(i) + f * (centre(i + 1) - centre(i))
        })
}

/// Index of the slot under `x`.
pub fn slot_at(x: f32, n: usize, plot: Rect) -> Option<usize> {
    if n == 0 || !(plot.left() <= x && x < plot.right()) {
        return None;
    }
    let w = plot.width() / n as f32;
    Some((((x - plot.left()) / w) as usize).min(n - 1))
}

/// Show every k-th strike label: the smallest k whose labels, centred on
/// their slots, keep `gap` px apart. `usize::MAX` (first label only) when the
/// slots have no width.
pub fn label_stride(slot_w: f32, label_w: f32, gap: f32) -> usize {
    if !(slot_w.is_finite() && slot_w > 0.0) {
        return usize::MAX;
    }
    let k = ((label_w + gap) / slot_w).ceil();
    if k.is_finite() {
        (k as usize).max(1)
    } else {
        usize::MAX
    }
}

/// 1234567 -> "1,234,567".
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "1.20" -> "1.2", "45.0" -> "45"; text without a point is kept.
fn trim_zeros(s: &str) -> String {
    if !s.contains('.') {
        return s.to_string();
    }
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Size of a dollar amount in K, M or B: two decimals under 10, one above.
fn compact(a: f64) -> String {
    const UNITS: [(f64, &str); 4] = [(1.0, ""), (1e3, "K"), (1e6, "M"), (1e9, "B")];
    let pick = |&(u, s): &(f64, &str)| {
        let x = a / u;
        let dec: usize = if u == 1.0 {
            0
        } else if x < 10.0 {
            2
        } else {
            1
        };
        let scale = 10f64.powi(dec as i32);
        ((x * scale).round() / scale < 1_000.0 || s == "B")
            .then(|| format!("{}{s}", trim_zeros(&format!("{x:.dec$}"))))
    };
    UNITS
        .iter()
        .find_map(pick)
        .unwrap_or_else(|| format!("{a:.0}"))
}

/// Compact USD with a sign: "-$6.82M", "+$950", "$0". "n/a" when not finite.
pub fn money(v: f64) -> String {
    if !v.is_finite() {
        return "n/a".into();
    }
    let body = compact(v.abs());
    if body == "0" {
        return "$0".into();
    }
    format!("{}${body}", if v > 0.0 { "+" } else { "-" })
}

/// A strike or price without the unit: "60,000" from 1,000 up (whole), else
/// up to 6 significant digits ("2.5", "0.18").
pub fn strike(v: f64) -> String {
    if !v.is_finite() {
        return "n/a".into();
    }
    if v.abs() >= 1_000.0 {
        let sign = if v < 0.0 { "-" } else { "" };
        return format!("{sign}{}", thousands(v.abs().round() as u64));
    }
    trim_zeros(&crate::fmt::px(v))
}

/// A price in USD: "$58,412".
pub fn price(v: f64) -> String {
    if v.is_finite() {
        format!("${}", strike(v))
    } else {
        "n/a".into()
    }
}

/// Coins with the coin name: "12,346 BTC", "12.3 ETH", "1.50 SOL".
pub fn coins(v: f64, coin: &str) -> String {
    if !v.is_finite() {
        return "n/a".into();
    }
    let a = v.abs();
    let n = if a >= 1_000.0 {
        format!(
            "{}{}",
            if v < 0.0 { "-" } else { "" },
            thousands(a.round() as u64)
        )
    } else if a >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    };
    format!("{n} {coin}")
}

/// "HH:MM:SS" of a UTC time in ms.
pub fn hms(ms: i64) -> String {
    let s = ms.rem_euclid(MS_PER_DAY) / 1_000;
    format!("{:02}:{:02}:{:02}", s / 3_600, s / 60 % 60, s % 60)
}

/// "Strike 60,000: calls +$1.2M, puts -$400K, net +$800K".
pub fn hover_line(s: &Slot) -> String {
    format!(
        "Strike {}: calls {}, puts {}, net {}",
        strike(s.strike),
        money(s.call),
        money(s.put),
        money(s.call + s.put)
    )
}

/// USD axis of the drift chart: every finite call and put value and zero.
/// (-1, 1) when all of them are zero.
pub fn usd_range(points: &[DriftPoint]) -> (f64, f64) {
    let (lo, hi) = points
        .iter()
        .flat_map(|p| [p.call_net_usd, p.put_net_usd])
        .filter(|v| v.is_finite())
        .fold((0.0_f64, 0.0_f64), |(lo, hi), v| (lo.min(v), hi.max(v)));
    if hi - lo < 1e-9 {
        (-1.0, 1.0)
    } else {
        (lo, hi)
    }
}

/// Index axis of the drift chart over the finite prices above zero, padded by
/// 0.1% when they are all equal. `None` without a price.
pub fn index_range(points: &[DriftPoint]) -> Option<(f64, f64)> {
    let prices = points
        .iter()
        .map(|p| p.index)
        .filter(|v| v.is_finite() && *v > 0.0);
    let (lo, hi) = prices.fold(None, |acc: Option<(f64, f64)>, v| {
        Some(acc.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))))
    })?;
    if hi - lo > hi * 1e-9 {
        return Some((lo, hi));
    }
    let pad = (hi * 0.001).max(1e-9);
    Some((lo - pad, hi + pad))
}

/// Y of `v` on an axis from `lo` (bottom) to `hi` (top); the middle when the
/// axis has no span.
pub fn y_of(v: f64, lo: f64, hi: f64, plot: Rect) -> f32 {
    let span = hi - lo;
    if !(span.is_finite() && span > 0.0) {
        return plot.center().y;
    }
    plot.bottom() - ((v - lo) / span) as f32 * plot.height()
}

/// X of time `t` on an axis from `t0` to `t1`, ms; the left edge without span.
pub fn x_of(t: i64, t0: i64, t1: i64, plot: Rect) -> f32 {
    if t1 <= t0 {
        return plot.left();
    }
    plot.left() + ((t - t0) as f64 / (t1 - t0) as f64) as f32 * plot.width()
}

// ------------------------------------------------------------ painters

/// What a strike chart draws.
pub struct StrikeChart<'a> {
    pub title: &'a str,
    pub slots: &'a [Slot],
    pub spot: f64,
    /// Where net gamma changes sign; drawn on the gamma chart only.
    pub flip: Option<f64>,
}

/// Panel with its title at the top left; returns its rect.
fn panel(ui: &mut Ui, title: &str, size: Vec2) -> (Rect, egui::Response, Painter) {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4.0, CELL);
    p.text(
        rect.left_top() + Vec2::new(12.0, 9.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(11.5),
        MUTED,
    );
    (rect, resp, p)
}

/// The one line under a panel title.
fn info_line(p: &Painter, rect: Rect, text: &str, color: Color32) {
    p.text(
        rect.left_top() + Vec2::new(12.0, 27.0),
        Align2::LEFT_TOP,
        text,
        FontId::monospace(11.0),
        color,
    );
}

/// Plot area inside a panel, leaving room for the title, the info line and
/// the axis labels. `None` when the panel is too small to plot in.
fn plot_area(rect: Rect, left: f32) -> Option<Rect> {
    let plot = Rect::from_min_max(
        rect.left_top() + Vec2::new(left, 48.0),
        rect.right_bottom() - Vec2::new(76.0, 24.0),
    );
    (plot.width() > 4.0 && plot.height() > 4.0).then_some(plot)
}

/// Strike chart: green call bars above zero, red put bars below, spot and flip
/// markers, thinned strike labels and the largest sizes on the y axis.
pub fn strike_chart(ui: &mut Ui, c: &StrikeChart, size: Vec2) {
    let (rect, resp, p) = panel(ui, c.title, size);
    let Some(plot) = plot_area(rect, 12.0) else {
        return;
    };
    if c.slots.is_empty() {
        info_line(&p, rect, "No strikes within 25% of spot.", MUTED);
        return;
    }
    let hovered = resp
        .hover_pos()
        .filter(|pos| plot.y_range().contains(pos.y))
        .and_then(|pos| slot_at(pos.x, c.slots.len(), plot));
    match hovered {
        Some(i) => info_line(&p, rect, &hover_line(&c.slots[i]), TEXT),
        None => info_line(&p, rect, "Point at a strike to read its values.", DIM),
    }
    paint_bars(&p, c.slots, plot, hovered);
    paint_marker(&p, c.slots, plot, c.spot, "spot", GOLD, 0.0);
    if let Some(flip) = c.flip {
        paint_marker(&p, c.slots, plot, flip, "flip", SIGNAL, 14.0);
    }
    paint_strike_labels(&p, c.slots, plot);
    let s = bar_scale(c.slots, plot);
    for (v, y, align) in [
        (s.top_usd, plot.top(), Align2::LEFT_TOP),
        (s.bottom_usd, plot.bottom(), Align2::LEFT_BOTTOM),
    ] {
        p.text(
            pos2(plot.right() + 8.0, y),
            align,
            money(v),
            FontId::monospace(AXIS_FONT),
            MUTED,
        );
    }
}

fn paint_bars(p: &Painter, slots: &[Slot], plot: Rect, hovered: Option<usize>) {
    if let Some(i) = hovered {
        p.rect_filled(slot_rect(i, slots.len(), plot), 0.0, LINE);
    }
    let s = bar_scale(slots, plot);
    p.hline(plot.x_range(), s.zero_y, Stroke::new(1.0, LINE));
    for b in bars(slots, plot) {
        if let Some(r) = b.call {
            p.rect_filled(r, 0.0, GREEN);
        }
        if let Some(r) = b.put {
            p.rect_filled(r, 0.0, RED);
        }
    }
}

fn paint_marker(p: &Painter, slots: &[Slot], plot: Rect, at: f64, name: &str, c: Color32, dy: f32) {
    let Some(x) = marker_x(slots, at, plot) else {
        return;
    };
    p.vline(x, plot.y_range(), Stroke::new(1.0, c));
    let galley = p.layout_no_wrap(name.to_string(), FontId::proportional(AXIS_FONT), c);
    let at = marker_label_pos(x, plot, galley.size().x, dy);
    // A backing in the panel colour, so a bar behind the label cannot hide it.
    let back = Rect::from_min_size(at, galley.size()).expand2(Vec2::new(3.0, 1.0));
    p.rect_filled(back, 0.0, CELL);
    p.galley(at, galley, c);
}

/// Left top corner of a marker label `w` wide: right of its line at `x`, or
/// left of it when it would leave the plot.
pub fn marker_label_pos(x: f32, plot: Rect, w: f32, dy: f32) -> Pos2 {
    let right = x + MARKER_LABEL_GAP;
    let left = if right + w > plot.right() {
        x - MARKER_LABEL_GAP - w
    } else {
        right
    };
    pos2(left, plot.top() + dy)
}

fn paint_strike_labels(p: &Painter, slots: &[Slot], plot: Rect) {
    let font = FontId::monospace(AXIS_FONT);
    let texts: Vec<String> = slots.iter().map(|s| strike(s.strike)).collect();
    let widest = texts
        .iter()
        .map(|t| p.layout_no_wrap(t.clone(), font.clone(), DIM).size().x)
        .fold(0.0_f32, f32::max);
    let n = slots.len();
    let k = label_stride(plot.width() / n as f32, widest, LABEL_GAP);
    for (i, t) in texts.into_iter().enumerate().step_by(k) {
        let x = slot_rect(i, n, plot).center().x;
        p.text(
            pos2(x, plot.bottom() + 6.0),
            Align2::CENTER_TOP,
            t,
            font.clone(),
            DIM,
        );
    }
}

/// Reads one series value from a drift point.
type Pick = fn(&DriftPoint) -> f64;

/// What the drift chart draws.
pub struct DriftChart<'a> {
    pub title: &'a str,
    pub points: &'a [DriftPoint],
    /// Left end of the time axis, ms.
    pub from_ms: i64,
    /// Newest trade counted, ms; the right end of the time axis.
    pub newest_ms: Option<i64>,
    /// The last values, shown under the title.
    pub last_line: &'a str,
}

/// Right end of the drift time axis, ms: the newest trade counted, or the
/// end of the last bucket when that is earlier or the newest time is not
/// known. A point's time is the exclusive end of its 5 minute bucket, which
/// can lie after the newest trade and after the current time. Always at
/// least 1 ms after `from_ms`.
pub fn drift_end_ms(points: &[DriftPoint], from_ms: i64, newest_ms: Option<i64>) -> i64 {
    let bucket_end = points.last().map(|p| p.time_ms);
    let end = match (bucket_end, newest_ms) {
        (Some(b), Some(n)) => b.min(n),
        (b, n) => b.or(n).unwrap_or(from_ms),
    };
    end.max(from_ms.saturating_add(1))
}

/// Net drift: calls green, puts red on one USD axis with a zero line, and the
/// index price muted on its own scale.
pub fn drift_chart(ui: &mut Ui, c: &DriftChart, size: Vec2) {
    let (rect, _, p) = panel(ui, c.title, size);
    info_line(&p, rect, c.last_line, TEXT);
    legend(&p, rect);
    let Some(plot) = plot_area(rect, 76.0) else {
        return;
    };
    let t1 = drift_end_ms(c.points, c.from_ms, c.newest_ms);
    // A point sits at its bucket end; the last one never past the newest trade.
    let at = |t: i64| x_of(t.min(t1), c.from_ms, t1, plot);
    let (lo, hi) = usd_range(c.points);
    p.hline(
        plot.x_range(),
        y_of(0.0, lo, hi, plot),
        Stroke::new(1.0, LINE),
    );
    paint_index(&p, c.points, plot, &at);
    let sides: [(Pick, Color32); 2] = [(|q| q.call_net_usd, GREEN), (|q| q.put_net_usd, RED)];
    for (pick, color) in sides {
        let line = c.points.iter().filter(|q| pick(q).is_finite());
        series(
            &p,
            line.map(|q| pos2(at(q.time_ms), y_of(pick(q), lo, hi, plot)))
                .collect(),
            color,
        );
    }
    axis_pair(
        &p,
        plot,
        plot.right() + 8.0,
        (money(hi), money(lo)),
        Align2::LEFT_TOP,
    );
    for (t, align) in [(c.from_ms, Align2::LEFT_TOP), (t1, Align2::RIGHT_TOP)] {
        let text = format!("{} UTC", crate::fmt::hm(t));
        let pos = pos2(at(t), plot.bottom() + 6.0);
        p.text(pos, align, text, FontId::monospace(AXIS_FONT), DIM);
    }
}

/// The index price as a muted line on its own scale, labelled on the left.
fn paint_index(p: &Painter, points: &[DriftPoint], plot: Rect, at: &dyn Fn(i64) -> f32) {
    let Some((lo, hi)) = index_range(points) else {
        return;
    };
    let pts = points
        .iter()
        .filter(|q| q.index.is_finite() && q.index > 0.0)
        .map(|q| pos2(at(q.time_ms), y_of(q.index, lo, hi, plot)));
    series(p, pts.collect(), MUTED);
    let labels = (price(hi), price(lo));
    axis_pair(p, plot, plot.left() - 8.0, labels, Align2::RIGHT_TOP);
}

/// A line through the points; one point is a dot.
fn series(p: &Painter, pts: Vec<Pos2>, color: Color32) {
    match pts.as_slice() {
        [] => {}
        [one] => {
            p.circle_filled(*one, 2.0, color);
        }
        _ => {
            p.add(Shape::line(pts, Stroke::new(1.6, color)));
        }
    }
}

/// Top and bottom labels of one axis at `x`.
fn axis_pair(p: &Painter, plot: Rect, x: f32, (top, bottom): (String, String), align: Align2) {
    let font = FontId::monospace(AXIS_FONT);
    p.text(pos2(x, plot.top()), align, top, font.clone(), MUTED);
    let bottom_align = Align2([align.x(), egui::Align::Max]);
    p.text(pos2(x, plot.bottom()), bottom_align, bottom, font, MUTED);
}

/// "calls", "puts", "index" at the top right, each after its colour mark.
fn legend(p: &Painter, rect: Rect) {
    let mut x = rect.right() - 12.0;
    for (name, color) in [("index", MUTED), ("puts", RED), ("calls", GREEN)] {
        let g = p.layout_no_wrap(name.into(), FontId::proportional(AXIS_FONT), MUTED);
        x -= g.size().x;
        p.galley(Pos2::new(x, rect.top() + 10.0), g, MUTED);
        x -= 14.0;
        let mark = Rect::from_center_size(pos2(x + 5.0, rect.top() + 16.5), Vec2::new(10.0, 4.0));
        p.rect_filled(mark, 1.0, color);
        x -= 12.0;
    }
}

#[cfg(test)]
#[path = "options_chart_tests.rs"]
mod tests;
