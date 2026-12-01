// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Order flow on the chart: the taker delta strip, the volume profile overlay and
//! the two toggles. Pure helpers come first so they can be tested without a window.

use std::ops::Range;

use eframe::egui::{
    Align2, Button, Color32, FontId, Painter, Pos2, Rect, RichText, Shape, Stroke, Ui, Vec2,
};
use kronos_core::Bar;
use kronos_core::indicators::{self, Profile};

use crate::chart::{ChartState, Pane, Scale};
use crate::theme::*;

/// Height of the delta strip.
pub const DELTA_H: f32 = 70.0;
/// The profile never grows past this share of the plot width.
pub const PROFILE_MAX_SHARE: f32 = 0.18;
/// Lines drawn with the CVD scale leave this much room under the strip label.
const CVD_TOP: f32 = 18.0;
pub const CVD_LABEL: &str = "CVD";
/// Distance of the first off-screen note from the pane edge, px.
pub const EDGE_PAD: f32 = 6.0;
/// Space between two stacked off-screen notes, px; more than the two
/// backing margins, so the backings never touch.
pub const EDGE_GAP: f32 = 4.0;
pub const EMPTY_TEXT: &str = "No recorded order flow in view. It records while the app is open.";
/// The empty text for a strip too narrow for the long one.
pub const EMPTY_TEXT_SHORT: &str = "No recorded order flow in view.";
/// Plots shorter than this get no strip, so the price pane keeps a usable height.
pub const MIN_PLOT_FOR_DELTA: f32 = 260.0;
/// Strips narrower than this show the short empty text.
const LONG_TEXT_MIN_W: f32 = 480.0;
/// Room kept free on each side of the long empty text, px.
const EMPTY_PAD: f32 = 8.0;

/// Strip height for a plot of `plot_h`: zero when off or when the plot is too short,
/// never more than 30% of the plot.
pub fn strip_height(on: bool, plot_h: f32) -> f32 {
    if on && plot_h >= MIN_PLOT_FOR_DELTA {
        DELTA_H.min(plot_h * 0.3)
    } else {
        0.0
    }
}

/// The four panes of the plot, top to bottom.
pub struct PaneRects {
    pub price: Rect,
    pub delta: Rect,
    pub vol: Rect,
    pub rsi: Rect,
}

/// Splits `plot`: the delta strip takes `delta_h`, the rest is price 68%, volume 12%
/// and RSI the remainder.
pub fn pane_rects(plot: Rect, delta_h: f32) -> PaneRects {
    let h = plot.height() - delta_h;
    let price = Rect::from_min_size(plot.min, Vec2::new(plot.width(), h * 0.68));
    let delta = Rect::from_min_size(
        Pos2::new(plot.left(), price.bottom()),
        Vec2::new(plot.width(), delta_h),
    );
    let vol = Rect::from_min_size(
        Pos2::new(plot.left(), delta.bottom()),
        Vec2::new(plot.width(), h * 0.12),
    );
    let rsi = Rect::from_min_max(Pos2::new(plot.left(), vol.bottom()), plot.max);
    PaneRects {
        price,
        delta,
        vol,
        rsi,
    }
}

/// The empty-state text of the recorded split that fits a strip `width`
/// wide. The chart reads `DeltaText::empty`.
#[cfg(test)]
pub fn empty_text(width: f32) -> &'static str {
    if width >= LONG_TEXT_MIN_W {
        EMPTY_TEXT
    } else {
        EMPTY_TEXT_SHORT
    }
}

/// What the delta strip says: its label, which names where the split comes
/// from, and its text when no candle in view has a split.
#[derive(Clone, Debug, PartialEq)]
pub struct DeltaText {
    pub label: String,
    pub empty: String,
    /// The empty text for a strip too narrow for `empty`.
    pub empty_short: String,
}

impl DeltaText {
    /// The texts of the split this app records itself.
    pub fn recorded() -> Self {
        Self {
            label: crate::flow_history::RECORDED_LABEL.into(),
            empty: EMPTY_TEXT.into(),
            empty_short: EMPTY_TEXT_SHORT.into(),
        }
    }

    /// The empty-state text for a strip `width` wide, by width alone.
    #[cfg(test)]
    pub fn empty(&self, width: f32) -> &str {
        self.fitting(width, |_| 0.0)
    }

    /// The empty-state text that fits a strip `width` wide: the long one
    /// only on a strip of `LONG_TEXT_MIN_W` or more where its measured width
    /// `text_w` leaves `EMPTY_PAD` on each side, else the short one.
    pub fn fitting(&self, width: f32, text_w: impl Fn(&str) -> f32) -> &str {
        let room = width - 2.0 * EMPTY_PAD;
        if width >= LONG_TEXT_MIN_W && text_w(&self.empty) <= room {
            &self.empty
        } else {
            &self.empty_short
        }
    }
}

/// "Delta +12.4k" for the hovered candle; `None` when it has no recorded split.
pub fn delta_readout(b: &Bar) -> Option<String> {
    let d = bar_delta(b)?;
    let sign = if d > 0.0 { "+" } else { "" };
    Some(format!("Delta {sign}{}", qty(d)))
}

/// Buy minus sell volume of one candle; `None` unless both sides were recorded.
pub fn bar_delta(b: &Bar) -> Option<f64> {
    match (b.buy_volume, b.sell_volume) {
        (Some(buy), Some(sell)) if buy.is_finite() && sell.is_finite() => Some(buy - sell),
        _ => None,
    }
}

/// One entry per candle: its delta, or `None` when it has no split.
pub fn deltas(bars: &[Bar]) -> Vec<Option<f64>> {
    bars.iter().map(bar_delta).collect()
}

/// Largest absolute delta among the candles and the forming one. `None` when there is none.
pub fn max_abs(deltas: &[Option<f64>], forming: Option<f64>) -> Option<f64> {
    deltas
        .iter()
        .copied()
        .chain([forming])
        .flatten()
        .filter(|d| d.is_finite())
        .map(f64::abs)
        .reduce(f64::max)
}

/// Signed bar height in pixels for `delta` (positive = up). Any non-zero delta gets at least 1 px.
pub fn signed_height(delta: f64, max_abs: f64, half: f32) -> f32 {
    if delta == 0.0 || !delta.is_finite() || max_abs <= 0.0 || max_abs.is_nan() {
        return 0.0;
    }
    let h = (delta.abs() / max_abs) as f32 * half;
    h.max(1.0).copysign(delta as f32)
}

/// Compact amount of the base asset: 812, 12.4k, 3.21M.
pub fn qty(v: f64) -> String {
    if !v.is_finite() {
        return "-".into();
    }
    let sign = if v < 0.0 { "-" } else { "" };
    let a = v.abs();
    match a {
        a if a >= 1e6 => format!("{sign}{:.2}M", a / 1e6),
        a if a >= 1e3 => format!("{sign}{:.1}k", a / 1e3),
        a if a >= 100.0 || a == 0.0 => format!("{sign}{a:.0}"),
        a => format!("{sign}{a:.2}"),
    }
}

/// What the profile cache is keyed by: the window's first and last candle time, its
/// candle count and a hash of every candle's time, range and volume (the live candle
/// grows in place and a reload can correct a candle in the middle).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileKey {
    pub first_t: i64,
    pub last_t: i64,
    pub count: usize,
    pub content: u64,
}

/// FNV-1a over the numbers the profile is built from.
fn content_hash(window: &[Bar]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in window {
        for word in [
            b.t_ms as u64,
            b.high.to_bits(),
            b.low.to_bits(),
            b.volume.to_bits(),
        ] {
            h = (h ^ word).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

pub fn profile_key(window: &[Bar]) -> Option<ProfileKey> {
    let (first, last) = (window.first()?, window.last()?);
    Some(ProfileKey {
        first_t: first.t_ms,
        last_t: last.t_ms,
        count: window.len(),
        content: content_hash(window),
    })
}

/// The volume profile of the visible window, rebuilt only when the key changes.
#[derive(Default)]
pub struct ProfileCache {
    key: Option<ProfileKey>,
    profile: Option<Profile>,
    /// How many times the profile was rebuilt (for tests).
    pub recomputes: u32,
}

impl ProfileCache {
    pub fn get(&mut self, window: &[Bar]) -> Option<&Profile> {
        let key = profile_key(window)?;
        if self.key != Some(key) {
            self.profile = indicators::volume_profile(window, indicators::PROFILE_BINS);
            self.key = Some(key);
            self.recomputes += 1;
        }
        self.profile.as_ref()
    }
}

/// Bar length per bin: the fullest bin gets `max_w`, empty or non-finite bins get 0.
pub fn profile_widths(bins: &[f64], max_w: f32) -> Vec<f32> {
    let max = bins
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .fold(0.0, f64::max);
    bins.iter()
        .map(|&v| {
            if max > 0.0 && v.is_finite() && v > 0.0 {
                (v / max) as f32 * max_w
            } else {
                0.0
            }
        })
        .collect()
}

/// True when bin `k` lies inside the value area (its middle is between low and high).
pub fn in_value_area(p: &Profile, k: usize, area: (f64, f64)) -> bool {
    let w = (p.hi - p.lo) / p.bins.len() as f64;
    let mid = p.lo + (k as f64 + 0.5) * w;
    mid >= area.0 && mid <= area.1
}

/// Volume bars of the candles in view, green for an up candle and red for a
/// down one, scaled to the largest.
pub(crate) fn draw_volume(p: &Painter, sc: &Scale, rect: Rect, bars: &[Bar], start: usize) {
    let max = bars.iter().map(|b| b.volume).fold(0.0, f64::max);
    if max <= 0.0 {
        return;
    }
    let inner = rect.shrink2(Vec2::new(0.0, 4.0));
    let w = (sc.bar_w * 0.7).clamp(1.0, 14.0);
    for (k, b) in bars.iter().enumerate() {
        let x = sc.x(start + k);
        let hgt = (b.volume / max) as f32 * inner.height();
        let c = if b.close >= b.open { GREEN } else { RED }.gamma_multiply(0.45);
        p.rect_filled(
            Rect::from_min_max(
                Pos2::new(x - w / 2.0, inner.bottom() - hgt),
                Pos2::new(x + w / 2.0, inner.bottom()),
            ),
            0.0,
            c,
        );
    }
}

/// `cvd_carry` is what the CVD line carries in from the candles before the
/// view; `text` is what the strip says (see `DeltaText`).
pub fn draw_delta(
    p: &Painter,
    sc: &Scale,
    rect: Rect,
    (bars, cvd_carry): (&[Bar], f64),
    forming: Option<(usize, f64)>,
    text: &DeltaText,
) {
    let label = |at: Pos2, align: Align2, text: String, color| {
        p.text(at, align, text, FontId::monospace(10.5), color);
    };
    label(
        rect.left_top() + Vec2::new(8.0, 4.0),
        Align2::LEFT_TOP,
        text.label.clone(),
        MUTED,
    );
    let ds = deltas(bars);
    let Some(max) = max_abs(&ds, forming.map(|f| f.1)) else {
        draw_empty(p, rect, text);
        return;
    };
    label(
        rect.right_top() + Vec2::new(-8.0, 4.0),
        Align2::RIGHT_TOP,
        qty(max),
        MUTED,
    );
    let inner = rect.shrink2(Vec2::new(0.0, 4.0));
    let (zero, half) = (inner.center().y, inner.height() / 2.0);
    p.hline(rect.left()..=rect.right(), zero, Stroke::new(1.0, LINE));
    let w = (sc.bar_w * 0.7).clamp(1.0, 14.0);
    let bar = |x: f32, d: f64, alpha: f32| {
        let h = signed_height(d, max, half);
        delta_bar(p, (x, w), (zero, h), alpha);
    };
    for (k, d) in ds.iter().enumerate() {
        if let Some(d) = d {
            bar(sc.x(sc.start + k), *d, 0.85);
        }
    }
    draw_cvd(p, sc, rect, (&ds, cvd_carry), &text.label);
    if let Some((i, d)) = forming.filter(|(i, _)| sc.x(*i) < rect.right()) {
        bar(sc.x(i), d, 0.35);
    }
}

/// One delta bar `w` wide at `x`, from the `zero` line `h` px up (or down
/// when negative), green for buying and red for selling, at `alpha`.
fn delta_bar(p: &Painter, (x, w): (f32, f32), (zero, h): (f32, f32), alpha: f32) {
    if h == 0.0 {
        return;
    }
    let c = if h > 0.0 { GREEN } else { RED }.gamma_multiply(alpha);
    let (top, bot) = if h > 0.0 {
        (zero - h, zero)
    } else {
        (zero, zero - h)
    };
    p.rect_filled(
        Rect::from_min_max(Pos2::new(x - w / 2.0, top), Pos2::new(x + w / 2.0, bot)),
        0.0,
        c,
    );
}

/// The empty-state text below the label: the long one when it fits the
/// strip as measured, else the short one, clipped to the strip.
fn draw_empty(p: &Painter, rect: Rect, text: &DeltaText) {
    let font = FontId::monospace(10.5);
    let measure = |s: &str| p.layout_no_wrap(s.into(), font.clone(), DIM).size().x;
    let shown = text.fitting(rect.width(), measure);
    p.with_clip_rect(rect).text(
        rect.center_top() + Vec2::new(0.0, 22.0),
        Align2::CENTER_TOP,
        shown,
        font.clone(),
        DIM,
    );
}

/// Running total of the deltas. A candle with no split is `None` and the total
/// restarts from 0 after it, so no value ever bridges a gap. The chart uses
/// `cvd_series_from`, which continues the total from before the view.
#[cfg(test)]
pub fn cvd_series(deltas: &[Option<f64>]) -> Vec<Option<f64>> {
    cvd_series_from(0.0, deltas)
}

/// What the CVD carries into the view: the running total, at the candle
/// before the view, of the unbroken run of candles with a split that ends
/// there (`before` is every candle before the view). 0 after a gap. Added
/// in the same order as `cvd_series`, so panning never changes a value.
pub fn cvd_carry(before: &[Bar]) -> f64 {
    let run: Vec<f64> = before.iter().rev().map_while(bar_delta).collect();
    run.iter().rev().fold(0.0, |total, d| total + d)
}

/// `cvd_series` continuing from `carry` (see `cvd_carry`).
pub fn cvd_series_from(carry: f64, deltas: &[Option<f64>]) -> Vec<Option<f64>> {
    let mut total = carry;
    deltas
        .iter()
        .map(|d| {
            total = d.map_or(0.0, |d| total + d);
            d.map(|_| total)
        })
        .collect()
}

/// Index ranges of unbroken stretches with a value, two candles or longer: the
/// only stretches that make a line.
pub fn cvd_runs(series: &[Option<f64>]) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    let mut k = 0;
    while k < series.len() {
        let len = series[k..].iter().take_while(|v| v.is_some()).count();
        if len >= 2 {
            runs.push(k..k + len);
        }
        k += len.max(1);
    }
    runs
}

/// Lowest and highest value of the drawn runs; `None` when nothing is drawn.
pub fn cvd_extent(series: &[Option<f64>], runs: &[Range<usize>]) -> Option<(f64, f64)> {
    runs.iter()
        .flat_map(|r| series[r.clone()].iter().flatten().copied())
        .filter(|v| v.is_finite())
        .fold(None, |acc, v| match acc {
            None => Some((v, v)),
            Some((lo, hi)) => Some((lo.min(v), hi.max(v))),
        })
}

/// Pixel row of `v` when `lo` sits on `bottom` and `hi` on `top`; a flat line is centred.
pub fn cvd_y(v: f64, lo: f64, hi: f64, top: f32, bottom: f32) -> f32 {
    if hi <= lo {
        return (top + bottom) / 2.0;
    }
    bottom - ((v - lo) / (hi - lo)) as f32 * (bottom - top)
}

/// "CVD +1.2k": the name and the last value of the line.
pub fn cvd_label(last: f64) -> String {
    let sign = if last > 0.0 { "+" } else { "" };
    format!("{CVD_LABEL} {sign}{}", qty(last))
}

/// The CVD line on its own scale inside the strip, one piece per unbroken run.
fn draw_cvd(p: &Painter, sc: &Scale, rect: Rect, (ds, carry): (&[Option<f64>], f64), label: &str) {
    let series = cvd_series_from(carry, ds);
    let runs = cvd_runs(&series);
    let (Some((lo, hi)), Some(end)) = (cvd_extent(&series, &runs), runs.last().map(|r| r.end - 1))
    else {
        return;
    };
    let (top, bottom) = (rect.top() + CVD_TOP, rect.bottom() - 4.0);
    let line = p.with_clip_rect(rect);
    for run in runs {
        let pts: Vec<Pos2> = run
            .filter_map(|k| Some((k, series[k]?)))
            .map(|(k, v)| Pos2::new(sc.x(sc.start + k), cvd_y(v, lo, hi, top, bottom)))
            .collect();
        line.add(Shape::line(pts, Stroke::new(1.5, GOLD)));
    }
    let font = FontId::monospace(10.5);
    let label_w = p.layout_no_wrap(label.into(), font.clone(), MUTED).size().x;
    if let Some(last) = series[end] {
        p.text(
            rect.left_top() + Vec2::new(8.0 + label_w + 14.0, 4.0),
            Align2::LEFT_TOP,
            cvd_label(last),
            font,
            MUTED,
        );
    }
}

/// Stretches of two or more candles with a finite value inside one UTC day, so
/// the line breaks at a missing value and a day start is a jump, not a slope.
pub fn avwap_runs(bars: &[Bar], vals: &[f64]) -> Vec<Range<usize>> {
    let day = |b: &Bar| b.t_ms.div_euclid(86_400_000);
    let n = bars.len().min(vals.len());
    let mut runs = Vec::new();
    let mut from: Option<usize> = None;
    for k in 0..n {
        let new_day = k > 0 && day(&bars[k]) != day(&bars[k - 1]);
        if (new_day || !vals[k].is_finite())
            && let Some(f) = from.take()
            && k - f >= 2
        {
            runs.push(f..k);
        }
        if vals[k].is_finite() && from.is_none() {
            from = Some(k);
        }
    }
    if let Some(f) = from.filter(|f| n - f >= 2) {
        runs.push(f..n);
    }
    runs
}

/// The day-anchored VWAP over the candles of `bars` (`vals` is the same window).
pub fn draw_avwap(p: &Painter, sc: &Scale, pp: &Pane, bars: &[Bar], vals: &[f64]) {
    for run in avwap_runs(bars, vals) {
        let pts: Vec<Pos2> = run
            .map(|k| Pos2::new(sc.x(sc.start + k), pp.y(vals[k])))
            .collect();
        p.add(Shape::line(pts, Stroke::new(1.5, SIGNAL)));
    }
}

/// Where `y` sits when it is outside the pane: `Some(true)` above its top,
/// `Some(false)` below its bottom, `None` inside it or not a number.
pub fn outside_view(y: f32, top: f32, bottom: f32) -> Option<bool> {
    match y {
        y if !y.is_finite() => None,
        y if y < top => Some(true),
        y if y > bottom => Some(false),
        _ => None,
    }
}

/// The edge note for an anchored VWAP that is off screen.
pub fn avwap_edge_text(v: f64, above: bool) -> String {
    let side = if above { "above" } else { "below" };
    format!("AVWAP {}, {side} the view", crate::fmt::px(v))
}

/// A note at the top or bottom edge of the price pane about a line that is
/// out of view, so switching the line on never looks like nothing happened.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeNote {
    pub text: String,
    /// True for a line above the view, false for one below it.
    pub above: bool,
    pub color: Color32,
}

/// The edge note for the newest anchored VWAP when it is not in view.
pub fn avwap_edge_note(pp: &Pane, vals: &[f64]) -> Option<EdgeNote> {
    let v = vals.iter().rev().copied().find(|v| v.is_finite())?;
    let above = outside_view(pp.y(v), pp.rect.top(), pp.rect.bottom())?;
    Some(EdgeNote {
        text: avwap_edge_text(v, above),
        above,
        color: SIGNAL,
    })
}

/// Tops of stacked edge notes inside `rect`: `notes` holds each note's side
/// (true for above) and height. Notes above go from the top down, notes
/// below from the bottom up, in the order given, `EDGE_GAP` apart.
pub fn edge_note_tops(rect: Rect, notes: &[(bool, f32)]) -> Vec<f32> {
    let mut down = rect.top() + EDGE_PAD;
    let mut up = rect.bottom() - EDGE_PAD;
    notes
        .iter()
        .map(|&(above, h)| {
            if above {
                let top = down;
                down += h + EDGE_GAP;
                top
            } else {
                up -= h;
                let top = up;
                up -= EDGE_GAP;
                top
            }
        })
        .collect()
}

/// Draws the edge notes centred across `rect`, stacked by `edge_note_tops`,
/// each on a backing.
pub fn draw_edge_notes(p: &Painter, rect: Rect, notes: &[EdgeNote]) {
    let galleys: Vec<_> = notes
        .iter()
        .map(|n| p.layout_no_wrap(n.text.clone(), FontId::monospace(10.0), n.color))
        .collect();
    let sides: Vec<(bool, f32)> = notes
        .iter()
        .zip(&galleys)
        .map(|(n, g)| (n.above, g.size().y))
        .collect();
    let tops = edge_note_tops(rect, &sides);
    for ((n, g), top) in notes.iter().zip(galleys).zip(tops) {
        let at = Pos2::new(rect.center().x - g.size().x / 2.0, top);
        crate::chart_labels::paint_backing(p, Rect::from_min_size(at, g.size()));
        p.galley(at, g, n.color);
    }
}

/// The chart toggles of the tool strip, top to bottom, each followed by a
/// gap. Each one's hover text is its explanation from `help`.
pub fn toggle_column(ui: &mut Ui, c: &mut ChartState) {
    for (on, name) in [
        (&mut c.show_bb, "BB"),
        (&mut c.show_fib, "FIB"),
        (&mut c.show_signals, "SIG"),
        (&mut c.show_trades, "TRD"),
        (&mut c.show_delta, "DELTA"),
        (&mut c.show_profile, "PROF"),
        (&mut c.show_footprint, "FP"),
        (&mut c.show_avwap, "AVWAP"),
        (&mut c.show_gex, "GEX"),
    ] {
        overlay_toggle(ui, on, name, switch_hover(name));
        ui.add_space(6.0);
    }
}

/// The hover text of a chart switch: its explanation, or its name when
/// `help` has none.
pub fn switch_hover(name: &str) -> &str {
    crate::help::switch(name).unwrap_or(name)
}

/// The volume profile bands and the POC line. Returns the POC price, USD,
/// when finite; its label is drawn later by `draw_poc_label`, over the candles.
pub fn draw_profile(p: &Painter, pp: &Pane, plot: Rect, prof: &Profile) -> Option<f64> {
    let max_w = plot.width() * PROFILE_MAX_SHARE;
    let widths = profile_widths(&prof.bins, max_w);
    let area = indicators::value_area(prof, indicators::VALUE_AREA);
    let step = (prof.hi - prof.lo) / prof.bins.len() as f64;
    for (k, w) in widths.iter().enumerate().filter(|(_, w)| **w > 0.0) {
        let (y_top, y_bot) = (
            pp.y(prof.lo + (k + 1) as f64 * step),
            pp.y(prof.lo + k as f64 * step),
        );
        let alpha = if in_value_area(prof, k, area) {
            0.30
        } else {
            0.16
        };
        p.rect_filled(
            Rect::from_min_max(
                Pos2::new(plot.right() - w, y_top),
                Pos2::new(plot.right(), (y_bot - 1.0).max(y_top + 1.0)),
            ),
            0.0,
            BAND.gamma_multiply(alpha),
        );
    }
    let poc = indicators::poc(prof);
    if !poc.is_finite() {
        return None;
    }
    p.hline(
        plot.left()..=plot.right(),
        pp.y(poc),
        Stroke::new(1.0, SIGNAL.gamma_multiply(0.7)),
    );
    Some(poc)
}

/// The POC price label on its backing, clear of its line, the last-price
/// line at `last_y` and the fib label rectangles in `avoid`.
pub fn draw_poc_label(p: &Painter, pp: &Pane, poc: f64, last_y: f32, avoid: &[Rect]) {
    let g = p.layout_no_wrap(crate::fmt::px(poc), FontId::monospace(9.5), SIGNAL);
    let r = crate::chart_labels::poc_label_rect(pp.rect, pp.y(poc), g.size(), Some(last_y), avoid);
    crate::chart_labels::paint_backing(p, r);
    p.galley(r.min, g, SIGNAL);
}

/// One chart toggle in the tool strip: gold when on, dim when off.
pub fn overlay_toggle(ui: &mut Ui, on: &mut bool, name: &str, hover: &str) {
    let color = if *on { GOLD } else { DIM };
    let b = Button::new(RichText::new(name).monospace().size(10.5).color(color)).frame(false);
    if ui.add(b).on_hover_text(hover).clicked() {
        *on = !*on;
    }
}

#[cfg(test)]
#[path = "chart_flow_tests.rs"]
mod tests;
