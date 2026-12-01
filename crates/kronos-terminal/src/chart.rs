// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The chart: candles, Bollinger bands, swing fib, signal and trade markers,
//! volume, RSI and one tick row per condition. All panes share one x scale.

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use kronos_backtest::Trade;
use kronos_core::{Bar, Evaluation, Preset, indicators};

use crate::chart_gex::{self, GexView};
use crate::{chart_flow, chart_footprint, chart_labels, fmt, theme::*};

const AXIS_W: f32 = 74.0;
const TIME_H: f32 = 18.0;
const ROW_H: f32 = 14.0;
const FIB_LEVELS: [f64; 7] = [0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0];
const FIB_LOOKBACK: usize = 30;
/// Label priority as indexes into `FIB_LEVELS`: 0%, 100%, 61.8%, 50%, 38.2%, 23.6%, 78.6%.
const FIB_LABEL_ORDER: [usize; 7] = [0, 6, 4, 3, 2, 1, 5];
/// Fewest and most candles in view (the footprint may show fewer, see
/// `chart_footprint::min_visible`).
pub const MIN_VISIBLE: usize = 20;
pub const MAX_VISIBLE: usize = 1_000;

pub struct ChartState {
    pub visible: usize,
    /// Bars hidden to the right of the view (0 = pinned to the latest bar).
    pub offset: usize,
    pub show_bb: bool,
    pub show_fib: bool,
    pub show_signals: bool,
    pub show_trades: bool,
    /// Taker delta strip under the price plot.
    pub show_delta: bool,
    /// Volume profile bars on the right edge of the price plot.
    pub show_profile: bool,
    /// Price rows inside each candle; needs wide candles.
    pub show_footprint: bool,
    /// Day-anchored VWAP line over the candles.
    pub show_avwap: bool,
    /// Gamma levels from option open interest (see `chart_gex`).
    pub show_gex: bool,
    /// What the delta strip says; set each frame for the chosen source.
    pub delta_text: chart_flow::DeltaText,
    profile_cache: chart_flow::ProfileCache,
    fp_cache: chart_footprint::FpCache,
    drag_carry: f32,
}

impl Default for ChartState {
    fn default() -> Self {
        Self {
            visible: 140,
            offset: 0,
            show_bb: true,
            show_fib: true,
            show_signals: true,
            show_trades: true,
            show_delta: true,
            show_profile: false,
            show_footprint: false,
            show_avwap: false,
            show_gex: true,
            delta_text: chart_flow::DeltaText::recorded(),
            profile_cache: chart_flow::ProfileCache::default(),
            fp_cache: chart_footprint::FpCache::default(),
            drag_carry: 0.0,
        }
    }
}

/// Display-only series computed once per data load.
pub struct Overlays {
    pub bb_mid: Vec<f64>,
    pub bb_up: Vec<f64>,
    pub bb_lo: Vec<f64>,
    pub rsi: Vec<f64>,
    /// VWAP restarting at each UTC day start.
    pub avwap: Vec<f64>,
}

impl Overlays {
    pub fn new(bars: &[Bar]) -> Self {
        let close: Vec<f64> = bars.iter().map(|b| b.close).collect();
        let (bb_mid, bb_up, bb_lo) = indicators::bollinger(&close, 20, 2.0);
        Self {
            bb_mid,
            bb_up,
            bb_lo,
            rsi: indicators::rsi(&close, 14),
            avwap: indicators::anchored_vwap(bars, indicators::Anchor::Day),
        }
    }
}

/// A trade the user took by hand (paper), drawn in a different color than bot trades.
#[derive(Clone)]
pub struct ManualMark {
    /// Open time of the candle the trade was taken on. Indices shift when the
    /// window slides, timestamps do not.
    pub t_ms: i64,
    pub px: f64,
}

pub struct ChartInput<'a> {
    pub bars: &'a [Bar],
    /// Exclusive end: in replay this is cursor + 1.
    pub end: usize,
    pub forming: Option<&'a Bar>,
    /// Taker delta (buy minus sell) recorded so far in the still-forming candle.
    pub forming_delta: Option<f64>,
    pub eval: &'a Evaluation,
    pub preset: &'a Preset,
    pub overlays: &'a Overlays,
    pub trades: &'a [Trade],
    /// Index in `bars` of the candle that trade indices count from (the backtest range start).
    pub trade_offset: usize,
    /// First and last candle of the backtest range, set when the range is not All.
    pub range_edges: Option<(usize, usize)>,
    pub manual: &'a [ManualMark],
    /// The recorder the footprint is read from, with the candle length.
    pub flow: Option<chart_footprint::FlowSource<'a>>,
}

pub(crate) struct Scale {
    pub(crate) left: f32,
    pub(crate) bar_w: f32,
    pub(crate) start: usize,
}

impl Scale {
    pub(crate) fn x(&self, i: usize) -> f32 {
        self.left + (i as f32 - self.start as f32 + 0.5) * self.bar_w
    }
}

pub(crate) struct Pane {
    pub(crate) rect: Rect,
    pub(crate) lo: f64,
    pub(crate) hi: f64,
}

impl Pane {
    pub(crate) fn y(&self, v: f64) -> f32 {
        let t = ((self.hi - v) / (self.hi - self.lo).max(f64::EPSILON)) as f32;
        self.rect.top() + t * self.rect.height()
    }
    fn value_at(&self, y: f32) -> f64 {
        self.hi - ((y - self.rect.top()) / self.rect.height()) as f64 * (self.hi - self.lo)
    }
}

fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

fn finite_range(it: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    it.filter(|v| v.is_finite()).fold(None, |acc, v| match acc {
        None => Some((v, v)),
        Some((lo, hi)) => Some((lo.min(v), hi.max(v))),
    })
}

/// `show_with` without GEX levels, for the tests that predate them.
#[cfg(test)]
pub fn show(ui: &mut Ui, st: &mut ChartState, input: &ChartInput) {
    show_with(ui, st, input, None);
}

/// Draws the chart and handles zoom (scroll), pan (drag) and the crosshair.
/// The GEX levels are drawn while `st.show_gex` is on.
pub fn show_with(ui: &mut Ui, st: &mut ChartState, input: &ChartInput, gex: Option<&GexView>) {
    let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let full = resp.rect;
    painter.rect_filled(full, 0.0, BG);
    let end = input.end.min(input.bars.len());
    if end == 0 {
        painter.text(
            full.center(),
            Align2::CENTER_CENTER,
            "No candles yet",
            FontId::proportional(14.0),
            MUTED,
        );
        return;
    }

    // Zoom and pan. The footprint may zoom closer; turned off, the view
    // goes back to the plain limit.
    let min_vis = chart_footprint::min_visible(st.show_footprint);
    st.visible = st.visible.clamp(min_vis, MAX_VISIBLE);
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            let factor = (1.0 - scroll * 0.002).clamp(0.8, 1.25);
            st.visible =
                ((st.visible as f32 * factor).round() as usize).clamp(min_vis, MAX_VISIBLE);
        }
    }
    let rows = input.preset.conditions.len() + 1;
    let rows_h = rows as f32 * ROW_H + 6.0;
    let plot = Rect::from_min_max(
        full.min,
        Pos2::new(full.right() - AXIS_W, full.bottom() - TIME_H - rows_h),
    );
    let bar_w = plot.width() / st.visible as f32;
    if resp.dragged() {
        st.drag_carry += resp.drag_delta().x / bar_w;
        let whole = st.drag_carry.trunc();
        st.drag_carry -= whole;
        st.offset =
            (st.offset as i64 + whole as i64).clamp(0, end.saturating_sub(10) as i64) as usize;
    }

    let last = end - st.offset.min(end - 1);
    let start = last.saturating_sub(st.visible);
    let sc = Scale {
        left: plot.left(),
        bar_w,
        start,
    };
    let bars = &input.bars[start..last];
    let ov = input.overlays;

    // Pane split: the delta strip (when on and the plot is tall enough) takes a
    // fixed height, the rest is price 68%, volume 12%, RSI 20%.
    let delta_h = chart_flow::strip_height(st.show_delta, plot.height());
    let chart_flow::PaneRects {
        price: price_rect,
        delta: delta_rect,
        vol: vol_rect,
        rsi: rsi_rect,
    } = chart_flow::pane_rects(plot, delta_h);

    let mut prices: Vec<f64> = bars.iter().flat_map(|b| [b.high, b.low]).collect();
    if st.show_bb {
        prices.extend(
            ov.bb_up[start..last]
                .iter()
                .chain(&ov.bb_lo[start..last])
                .copied(),
        );
    }
    let (lo, hi) = finite_range(prices.into_iter()).unwrap_or((0.0, 1.0));
    let pad = (hi - lo).max(hi * 1e-4) * 0.06;
    let pp = Pane {
        rect: price_rect.shrink2(Vec2::new(0.0, 8.0)),
        lo: lo - pad,
        hi: hi + pad,
    };

    draw_grid(&painter, &pp, plot, full);
    let panes = [delta_rect, vol_rect, rsi_rect];
    for r in panes.iter().filter(|r| r.height() > 0.0) {
        painter.hline(r.left()..=full.right(), r.top(), Stroke::new(1.0, LINE));
    }
    let poc = match (st.show_profile, st.profile_cache.get(bars)) {
        (true, Some(prof)) => chart_flow::draw_profile(&painter, &pp, plot, prof),
        _ => None,
    };

    if st.show_bb {
        for (series, w) in [(&ov.bb_up, 1.0), (&ov.bb_lo, 1.0), (&ov.bb_mid, 0.6)] {
            polyline(
                &painter,
                &sc,
                &pp,
                &series[start..last],
                start,
                Stroke::new(w, BAND.gamma_multiply(0.75)),
            );
        }
    }
    if let Some((a, z)) = input.range_edges {
        // Thin lines on the first and last candle of the tested period.
        for i in [a, z].into_iter().filter(|i| (start..last).contains(i)) {
            painter.vline(sc.x(i), plot.y_range(), Stroke::new(1.0, LINE));
        }
    }
    if st.show_avwap {
        let clip = painter.with_clip_rect(price_rect);
        chart_flow::draw_avwap(&clip, &sc, &pp, bars, &ov.avwap[start..last]);
    }
    let mut fp_drawn = 0;
    let fp_mode = st.show_footprint && chart_footprint::fits(bar_w);
    let ly = pp.y(input.bars[last - 1].close);
    let show_fib = st.show_fib && last >= FIB_LOOKBACK;
    let fib = |p: &egui::Painter| {
        let from = last - FIB_LOOKBACK;
        draw_fib(p, &sc, &pp, &input.bars[from..last], from, plot.right())
    };
    let mut fib_labels = Vec::new();
    let gex = gex.filter(|_| st.show_gex);
    if let Some(g) = gex {
        chart_gex::draw_lines(&painter, &pp, g);
    }
    if fp_mode {
        // Level lines go under the cells, so none runs through a number.
        if show_fib {
            fib_labels = fib(&painter);
        }
        chart_labels::last_price_line(&painter, plot, ly);
        let fp = (price_rect, input.flow.as_ref());
        fp_drawn = chart_footprint::draw_window(&painter, fp, &sc, &pp, &mut st.fp_cache, bars);
    } else {
        draw_candles(&painter, &sc, &pp, bars, start);
    }
    if st.show_footprint {
        let slot = (bar_w, st.visible <= min_vis);
        chart_footprint::draw_note(&painter, price_rect, slot, fp_drawn);
    }
    if let (Some(f), true) = (input.forming, st.offset == 0 && end == input.bars.len()) {
        let x = sc.x(last);
        if x < plot.right() && fp_mode {
            chart_footprint::side_candle(&painter, x, bar_w, &pp, f, 0.35);
        } else if x < plot.right() {
            candle(&painter, x, bar_w, &pp, f, 0.35);
        }
    }
    if show_fib && !fp_mode {
        fib_labels = fib(&painter);
    }
    if st.show_signals {
        for i in start.max(1)..last {
            if input.eval.signal[i] && !input.eval.signal[i - 1] {
                tri(
                    &painter,
                    Pos2::new(sc.x(i), pp.y(input.bars[i].low) + 9.0),
                    4.5,
                    true,
                    SIGNAL,
                );
            }
        }
    }
    if st.show_trades {
        let off = input.trade_offset;
        for t in input
            .trades
            .iter()
            .filter(|t| crate::range::visible_before(off, t.entry_idx, last))
        {
            let (entry, exit) = (
                crate::range::to_full(off, t.entry_idx),
                crate::range::to_full(off, t.exit_idx),
            );
            if entry >= start {
                tri(
                    &painter,
                    Pos2::new(sc.x(entry), pp.y(input.bars[entry].low) + 19.0),
                    4.5,
                    true,
                    GOLD,
                );
            }
            if exit < last && exit >= start {
                let p = Pos2::new(sc.x(exit), pp.y(t.exit_px));
                let c = if t.pnl > 0.0 { GREEN } else { RED };
                painter.circle_stroke(p, 3.5, Stroke::new(1.5, c));
            }
        }
        for (idx, m) in input
            .manual
            .iter()
            .filter_map(|m| {
                input
                    .bars
                    .binary_search_by_key(&m.t_ms, |b| b.t_ms)
                    .ok()
                    .map(|i| (i, m))
            })
            .filter(|(i, _)| *i >= start && *i < last)
        {
            tri(&painter, Pos2::new(sc.x(idx), pp.y(m.px)), 5.0, true, TEXT);
        }
    }

    // Last price line and axis tag.
    let last_bar = &input.bars[last - 1];
    if !fp_mode {
        chart_labels::last_price_line(&painter, plot, ly);
    }
    axis_tag(
        &painter,
        plot.right(),
        ly,
        &fmt::px(last_bar.close),
        GOLD,
        ON_GOLD,
    );
    // The POC label after candles, bands, fib and the last-price line.
    if let Some(poc) = poc {
        chart_flow::draw_poc_label(&painter, &pp, poc, ly, &fib_labels);
    }
    let avwap_note = chart_flow::avwap_edge_note(&pp, &ov.avwap[start..last]);
    chart_gex::draw_over(&painter, &pp, gex, avwap_note.filter(|_| st.show_avwap));

    chart_flow::draw_volume(&painter, &sc, vol_rect, bars, start);
    if st.show_delta {
        let forming_on = st.offset == 0 && end == input.bars.len();
        let live = input
            .forming_delta
            .filter(|_| forming_on)
            .map(|d| (last, d));
        let carry = chart_flow::cvd_carry(&input.bars[..start]);
        chart_flow::draw_delta(
            &painter,
            &sc,
            delta_rect,
            (bars, carry),
            live,
            &st.delta_text,
        );
    }
    let rp = Pane {
        rect: rsi_rect.shrink2(Vec2::new(0.0, 6.0)),
        lo: 0.0,
        hi: 100.0,
    };
    for lvl in [30.0, 70.0] {
        painter.hline(
            plot.left()..=plot.right(),
            rp.y(lvl),
            Stroke::new(1.0, GRID),
        );
    }
    painter.extend(Shape::dashed_line(
        &[
            Pos2::new(plot.left(), rp.y(50.0)),
            Pos2::new(plot.right(), rp.y(50.0)),
        ],
        Stroke::new(1.0, DIM),
        3.0,
        4.0,
    ));
    polyline(
        &painter,
        &sc,
        &rp,
        &ov.rsi[start..last],
        start,
        Stroke::new(1.2, TEXT.gamma_multiply(0.85)),
    );

    draw_time_axis(
        &painter,
        &sc,
        input.bars,
        start,
        last,
        Rect::from_min_max(
            Pos2::new(plot.left(), plot.bottom()),
            Pos2::new(plot.right(), plot.bottom() + TIME_H),
        ),
    );
    let rows_rect = Rect::from_min_max(
        Pos2::new(plot.left(), plot.bottom() + TIME_H),
        Pos2::new(full.right(), full.bottom()),
    );
    draw_rows(&painter, &sc, input, start, last, rows_rect);

    // Crosshair and readouts follow the mouse, or sit on the newest bar.
    let hover = resp.hover_pos().filter(|p| plot.contains(*p));
    let idx = hover
        .map(|p| (start as f32 + ((p.x - plot.left()) / bar_w).floor()) as usize)
        .filter(|i| *i < last)
        .unwrap_or(last - 1);
    if let Some(p) = hover {
        let s = Stroke::new(1.0, DIM);
        painter.vline(sc.x(idx), plot.top()..=plot.bottom(), s);
        painter.hline(plot.left()..=plot.right(), p.y, s);
        if price_rect.contains(p) {
            axis_tag(
                &painter,
                plot.right(),
                p.y,
                &fmt::px(pp.value_at(p.y)),
                RAISED,
                TEXT,
            );
        }
    }
    readouts(&painter, plot, vol_rect, rsi_rect, input, idx, st.show_bb);
}

fn draw_grid(p: &egui::Painter, pp: &Pane, plot: Rect, full: Rect) {
    let step = nice_step((pp.hi - pp.lo) / 6.0);
    let mut v = (pp.lo / step).ceil() * step;
    while v < pp.hi {
        let y = pp.y(v);
        p.hline(plot.left()..=plot.right(), y, Stroke::new(1.0, GRID));
        p.text(
            Pos2::new(plot.right() + 8.0, y),
            Align2::LEFT_CENTER,
            fmt::px(v),
            mono(10.5),
            MUTED,
        );
        v += step;
    }
    p.vline(
        plot.right(),
        full.top()..=full.bottom(),
        Stroke::new(1.0, LINE),
    );
}

fn nice_step(raw: f64) -> f64 {
    if !raw.is_finite() || raw <= 0.0 {
        return 1.0;
    }
    let mag = 10f64.powf(raw.log10().floor());
    let n = raw / mag;
    mag * if n < 1.5 {
        1.0
    } else if n < 3.5 {
        2.0
    } else if n < 7.5 {
        5.0
    } else {
        10.0
    }
}

pub(crate) fn candle(p: &egui::Painter, x: f32, bar_w: f32, pp: &Pane, b: &Bar, alpha: f32) {
    let up = b.close >= b.open;
    let c = if up { GREEN } else { RED }.gamma_multiply(alpha);
    p.vline(x, pp.y(b.high)..=pp.y(b.low), Stroke::new(1.0, c));
    let body_w = (bar_w * 0.7).clamp(1.0, 14.0);
    let (top, bot) = (pp.y(b.open.max(b.close)), pp.y(b.open.min(b.close)));
    let r = Rect::from_min_max(
        Pos2::new(x - body_w / 2.0, top),
        Pos2::new(x + body_w / 2.0, bot.max(top + 1.0)),
    );
    p.rect_filled(r, 0.0, c);
}

fn draw_candles(p: &egui::Painter, sc: &Scale, pp: &Pane, bars: &[Bar], start: usize) {
    for (k, b) in bars.iter().enumerate() {
        candle(p, sc.x(start + k), sc.bar_w, pp, b, 1.0);
    }
}

fn polyline(p: &egui::Painter, sc: &Scale, pane: &Pane, ys: &[f64], start: usize, stroke: Stroke) {
    let mut run: Vec<Pos2> = Vec::new();
    let flush = |run: &mut Vec<Pos2>| {
        if run.len() > 1 {
            p.add(Shape::line(std::mem::take(run), stroke));
        }
        run.clear();
    };
    for (k, v) in ys.iter().enumerate() {
        if v.is_finite() {
            run.push(Pos2::new(sc.x(start + k), pane.y(*v)));
        } else {
            flush(&mut run);
        }
    }
    flush(&mut run);
}

/// Returns the rectangles of the fib labels drawn.
fn draw_fib(
    p: &egui::Painter,
    sc: &Scale,
    pp: &Pane,
    window: &[Bar],
    first: usize,
    right: f32,
) -> Vec<Rect> {
    let (hi_k, hi) = window
        .iter()
        .enumerate()
        .map(|(k, b)| (k, b.high))
        .fold((0, f64::MIN), |a, b| if b.1 > a.1 { b } else { a });
    let lo = window.iter().map(|b| b.low).fold(f64::MAX, f64::min);
    let x0 = sc.x(first).max(pp.rect.left());
    let mut ys: Vec<(f32, String)> = Vec::with_capacity(FIB_LEVELS.len());
    for lvl in FIB_LEVELS {
        let v = hi - (hi - lo) * lvl;
        let y = pp.y(v);
        ys.push((y, format!("{:.1}%  {}", lvl * 100.0, fmt::px(v))));
        let golden = (lvl - 0.618).abs() < 1e-9;
        if golden {
            let band = Rect::from_min_max(Pos2::new(x0, y - 3.0), Pos2::new(right, y + 3.0));
            p.rect_filled(band, 0.0, FIB.gamma_multiply(0.18));
        }
        p.hline(
            x0..=right,
            y,
            Stroke::new(
                if golden { 1.2 } else { 0.8 },
                FIB.gamma_multiply(if golden { 0.95 } else { 0.55 }),
            ),
        );
    }
    let labels = chart_labels::draw_fib_labels(p, &ys, right, &FIB_LABEL_ORDER, &mono(9.5));
    let hx = sc.x(first + hi_k);
    p.circle_stroke(Pos2::new(hx, pp.y(hi)), 3.0, Stroke::new(1.2, FIB));
    p.text(
        Pos2::new(hx, pp.y(hi) - 6.0),
        Align2::CENTER_BOTTOM,
        "Swing high",
        FontId::proportional(10.0),
        FIB,
    );
    let y = pp.rect.bottom() - 4.0;
    p.hline(x0..=right, y, Stroke::new(1.0, DIM));
    p.text(
        Pos2::new(right - 4.0, y - 2.0),
        Align2::RIGHT_BOTTOM,
        format!("{FIB_LOOKBACK}-candle lookback"),
        FontId::proportional(10.0),
        MUTED,
    );
    labels
}

fn tri(p: &egui::Painter, c: Pos2, r: f32, up: bool, color: Color32) {
    let s = if up { 1.0 } else { -1.0 };
    let pts = vec![
        Pos2::new(c.x, c.y - s * r),
        Pos2::new(c.x - r, c.y + s * r * 0.8),
        Pos2::new(c.x + r, c.y + s * r * 0.8),
    ];
    p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

fn axis_tag(p: &egui::Painter, x: f32, y: f32, text: &str, fill: Color32, color: Color32) {
    let r = Rect::from_min_size(Pos2::new(x + 1.0, y - 8.0), Vec2::new(AXIS_W - 4.0, 16.0));
    p.rect_filled(r, 2.0, fill);
    p.text(
        Pos2::new(r.left() + 6.0, y),
        Align2::LEFT_CENTER,
        text,
        mono(10.5),
        color,
    );
}

fn draw_time_axis(
    p: &egui::Painter,
    sc: &Scale,
    all: &[Bar],
    start: usize,
    last: usize,
    rect: Rect,
) {
    let every = ((90.0 / sc.bar_w).ceil() as usize).max(1);
    let mut prev_day = None;
    for i in (start..last).filter(|i| i % every == 0) {
        let x = sc.x(i);
        if x < rect.left() + 24.0 || x > rect.right() - 24.0 {
            continue;
        }
        let t = all[i].t_ms;
        let day = t.div_euclid(86_400_000);
        let label = if prev_day.is_some_and(|d| d != day) {
            fmt::date(t)
        } else {
            fmt::hm(t)
        };
        prev_day = Some(day);
        p.text(
            Pos2::new(x, rect.center().y),
            Align2::CENTER_CENTER,
            label,
            mono(10.0),
            MUTED,
        );
    }
    p.text(
        Pos2::new(rect.right() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        "UTC",
        mono(10.0),
        DIM,
    );
}

/// One row per condition plus an "all" row; a tick wherever that row was true.
fn draw_rows(
    p: &egui::Painter,
    sc: &Scale,
    input: &ChartInput,
    start: usize,
    last: usize,
    rect: Rect,
) {
    p.hline(
        rect.left()..=rect.right(),
        rect.top(),
        Stroke::new(1.0, LINE),
    );
    let conds = &input.preset.conditions;
    for r in 0..=conds.len() {
        let y = rect.top() + 4.0 + r as f32 * ROW_H + ROW_H / 2.0;
        let (label, color) = if r < conds.len() {
            ((r + 1).to_string(), SIGNAL.gamma_multiply(0.8))
        } else {
            ("all".to_string(), GOLD)
        };
        p.text(
            Pos2::new(rect.right() - AXIS_W + 8.0, y),
            Align2::LEFT_CENTER,
            label,
            mono(10.0),
            MUTED,
        );
        for i in start..last {
            let on = if r < conds.len() {
                input.eval.outputs.is_true(&conds[r], i)
            } else {
                input.eval.signal[i]
            };
            if on {
                p.vline(sc.x(i), (y - 4.0)..=(y + 4.0), Stroke::new(1.5, color));
            }
        }
    }
}

/// Header text on a plot-background rectangle so lines never strike through it.
fn header_line(p: &egui::Painter, at: Pos2, text: String, font: FontId, color: Color32) {
    let g = p.layout_no_wrap(text, font, color);
    chart_labels::paint_backing(p, Rect::from_min_size(at, g.size()));
    p.galley(at, g, color);
}

fn readouts(
    p: &egui::Painter,
    plot: Rect,
    vol: Rect,
    rsi: Rect,
    input: &ChartInput,
    i: usize,
    bb: bool,
) {
    let b = &input.bars[i];
    let x = plot.left() + 8.0;
    let mut line = format!(
        "{}  O {}  H {}  L {}  C {}  V {}",
        fmt::hm(b.t_ms),
        fmt::px(b.open),
        fmt::px(b.high),
        fmt::px(b.low),
        fmt::px(b.close),
        fmt::usd(b.volume * b.close)
    );
    if let Some(d) = chart_flow::delta_readout(b) {
        line.push_str("  ");
        line.push_str(&d);
    }
    header_line(p, Pos2::new(x, plot.top() + 8.0), line, mono(11.0), TEXT);
    let ov = input.overlays;
    if bb {
        let t = format!(
            "BB 20, 2 sd  {} / {} / {}",
            fmt::px(ov.bb_up[i]),
            fmt::px(ov.bb_mid[i]),
            fmt::px(ov.bb_lo[i])
        );
        header_line(p, Pos2::new(x, plot.top() + 24.0), t, mono(10.5), MUTED);
    }
    p.text(
        Pos2::new(x, vol.top() + 4.0),
        Align2::LEFT_TOP,
        format!("Volume {}", fmt::usd(b.volume * b.close)),
        mono(10.5),
        MUTED,
    );
    let r = ov.rsi[i];
    let rs = if r.is_finite() {
        format!("RSI 14  {r:.1}")
    } else {
        "RSI 14  -".into()
    };
    p.text(
        Pos2::new(x, rsi.top() + 4.0),
        Align2::LEFT_TOP,
        rs,
        mono(10.5),
        MUTED,
    );
}

#[cfg(test)]
#[path = "chart_tests.rs"]
mod tests;
