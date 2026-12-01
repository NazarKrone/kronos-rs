// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Backtest results: a tab row (Results, Equity, Drawdown, PnL Dist, Monthly,
//! Trades) and the body for each tab. Used by the builder's drawer and by the
//! full-screen Results view.

use eframe::egui::{
    self, Align2, Color32, FontId, Pos2, Rect, RichText, Role, Sense, Shape, Stroke, Ui, Vec2,
    WidgetInfo,
};
use kronos_backtest::stats;

use crate::app::Terminal;
use crate::icons::{self, Icon};
use crate::{fmt, theme::*};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Results,
    Equity,
    Drawdown,
    PnlDist,
    Monthly,
    Trades,
    MonteCarlo,
    Robust,
}

const TABS: [(Tab, Icon, &str); 8] = [
    (Tab::Results, Icon::Bars, "Results"),
    (Tab::Equity, Icon::LineUp, "Equity"),
    (Tab::Drawdown, Icon::LineDown, "Drawdown"),
    (Tab::PnlDist, Icon::Bars, "PnL Dist"),
    (Tab::Monthly, Icon::Grid, "Monthly"),
    (Tab::Trades, Icon::List, "Trades"),
    (Tab::MonteCarlo, Icon::Pulse, "Monte Carlo"),
    (Tab::Robust, Icon::Shield, "Stress test"),
];

pub(crate) const CELL: Color32 = Color32::from_rgb(0x16, 0x19, 0x20);

/// Draws the tab row. Returns true when a tab was clicked.
pub fn tab_bar(ui: &mut Ui, tab: &mut Tab) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (t, icon, name) in TABS {
            let on = *tab == t;
            let color = if on { SIGNAL } else { MUTED };
            let galley =
                ui.painter()
                    .layout_no_wrap(name.to_string(), FontId::proportional(12.5), color);
            let size = Vec2::new(galley.size().x + 38.0, 30.0);
            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
            resp.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, name));
            let resp = match crate::help::tab(name) {
                Some(text) => resp.on_hover_text(text),
                None => resp,
            };
            let hover = resp.hovered() && !on;
            let col = if hover { TEXT } else { color };
            let ic = Rect::from_center_size(
                Pos2::new(rect.left() + 17.0, rect.center().y),
                Vec2::splat(12.0),
            );
            icons::paint(ui.painter(), ic, icon, col);
            ui.painter().text(
                Pos2::new(rect.left() + 28.0, rect.center().y),
                Align2::LEFT_CENTER,
                name,
                FontId::proportional(12.5),
                col,
            );
            if on {
                ui.painter().hline(
                    rect.x_range().shrink(6.0),
                    rect.bottom() - 1.0,
                    Stroke::new(2.0, SIGNAL),
                );
            }
            if resp.clicked() {
                *tab = t;
                clicked = true;
            }
        }
    });
    clicked
}

/// The Range row above every tab. A change re-runs the backtest on the new period.
fn range_row(ui: &mut Ui, t: &mut Terminal) {
    let bars = t.snap.as_ref().map_or(&[][..], |s| s.bars.as_slice());
    if let Some(sel) = crate::range_row::range_row(ui, &mut t.range_ui, bars, &t.range) {
        t.range = sel;
        t.recompute();
    }
    ui.add_space(6.0);
}

pub fn body(ui: &mut Ui, t: &mut Terminal, tab: Tab) {
    range_row(ui, t);
    if t.report.is_none() {
        let why = t
            .preset_error
            .as_deref()
            .or(t.range_error.as_deref())
            .unwrap_or("waiting for candles");
        ui.add_space(12.0);
        let line = if t.needs_condition() {
            why.to_string()
        } else {
            format!("No backtest yet: {why}")
        };
        ui.label(RichText::new(line).color(MUTED));
        return;
    }
    match tab {
        Tab::MonteCarlo => return crate::results_mc::monte_carlo(ui, t),
        Tab::Robust => return crate::results_mc::robustness(ui, t),
        Tab::Trades => export_row(ui, t),
        _ => {}
    }
    let t: &Terminal = t;
    let Some(r) = t.report.as_ref() else { return };
    match tab {
        Tab::Results => cards(ui, t),
        Tab::Equity => {
            let label = format!(
                "Equity, marked to each close. Start {}",
                fmt::usd(t.cfg.start_equity)
            );
            series(ui, t, &r.equity, &label, fmt::usd, false);
        }
        Tab::Drawdown => {
            let dd: Vec<f64> = stats::drawdown_curve(&r.equity)
                .iter()
                .map(|v| v * 100.0)
                .collect();
            series(
                ui,
                t,
                &dd,
                "Drawdown from the running peak",
                |v| format!("{v:.2}%"),
                true,
            );
        }
        Tab::PnlDist => histogram(ui, t),
        Tab::Monthly => monthly(ui, t),
        Tab::Trades => trades(ui, t),
        Tab::MonteCarlo | Tab::Robust => {}
    }
}

/// Export button above the trade list, with the last result.
fn export_row(ui: &mut Ui, t: &mut Terminal) {
    ui.horizontal(|ui| {
        if ui
            .button("Export CSV")
            .on_hover_text("Trades and equity curve as two CSV files in ./exports")
            .clicked()
        {
            t.export_csv();
        }
        if let Some(note) = &t.export_note {
            ui.label(RichText::new(note).color(MUTED).size(11.5));
        }
    });
    ui.add_space(4.0);
}

pub(crate) fn signed(v: f64) -> Color32 {
    if v > 0.0 {
        GREEN
    } else if v < 0.0 {
        RED
    } else {
        TEXT
    }
}

fn opt(v: Option<f64>, f: impl Fn(f64) -> String) -> (String, Color32) {
    match v {
        Some(x) if x.is_finite() => (f(x), signed(x)),
        _ => ("n/a".into(), DIM),
    }
}

fn hours(ms: f64) -> String {
    let h = ms / 3_600_000.0;
    if h >= 72.0 {
        format!("{:.0}d", h / 24.0)
    } else if h >= 1.0 {
        format!("{h:.1}h")
    } else {
        format!("{:.0}m", ms / 60_000.0)
    }
}

fn cards(ui: &mut Ui, t: &Terminal) {
    let (Some(r), Some(s)) = (t.report.as_ref(), t.stats.as_ref()) else {
        return;
    };
    let m = &r.metrics;
    let pct = |x: f64| format!("{:.2}%", x * 100.0);
    let pf = match m.profit_factor {
        // + 0.0 turns -0.0 into 0.0.
        Some(v) => (
            format!("{:.2}", v + 0.0),
            if v >= 1.0 { GREEN } else { RED },
        ),
        None => ("no losses".into(), TEXT),
    };
    let dd = (
        pct(s.max_drawdown),
        if s.max_drawdown > 0.0 { RED } else { TEXT },
    );
    let bars = t.bt_bars();
    let span = match (bars.first(), bars.last()) {
        (Some(a), Some(b)) => hours((b.t_ms - a.t_ms) as f64),
        _ => "n/a".into(),
    };
    // Annualizing a few hours of candles gives numbers like -900. Below a week, say so.
    let week = 7 * 24 * 3_600_000;
    let long_enough = match (bars.first(), bars.last()) {
        (Some(a), Some(b)) => b.t_ms - a.t_ms >= week,
        _ => false,
    };
    let ratio = |v: Option<f64>| {
        if long_enough {
            opt(v, |x| format!("{x:.2}"))
        } else {
            ("under 7 days".into(), DIM)
        }
    };
    let cells: Vec<(&str, (String, Color32))> = vec![
        (
            "TOTAL RETURN",
            (pct(s.total_return), signed(s.total_return)),
        ),
        ("SHARPE", ratio(s.sharpe)),
        ("SORTINO", ratio(s.sortino)),
        ("MAX DRAWDOWN", dd),
        ("CALMAR", ratio(s.calmar)),
        ("WIN RATE", (pct(m.win_rate), TEXT)),
        ("PROFIT FACTOR", pf),
        ("TRADES", (m.trades.to_string(), TEXT)),
        ("EXPECTANCY", opt(s.expectancy_pct, pct)),
        ("AVG WIN", opt(s.avg_win_pct, pct)),
        ("AVG LOSS", opt(s.avg_loss_pct, pct)),
        (
            "AVG DURATION",
            (s.avg_duration_ms.map_or("n/a".into(), hours), TEXT),
        ),
        ("MAX WIN STREAK", (s.max_win_streak.to_string(), GREEN)),
        ("MAX LOSS STREAK", (s.max_loss_streak.to_string(), RED)),
        ("NET P&L", (fmt::usd(m.net_pnl), signed(m.net_pnl))),
        ("FEES PAID", (fmt::usd(m.fees), TEXT)),
        ("FUNDING", (fmt::usd(m.funding), signed(-m.funding))),
        ("BREAKEVEN WR", (pct(m.breakeven_win_rate), TEXT)),
        (
            "AVG R",
            (format!("{:+.2} R", m.expectancy_r), signed(m.expectancy_r)),
        ),
        ("CANDLES", (bars.len().to_string(), TEXT)),
        ("SPAN", (span, TEXT)),
    ];
    card_grid(ui, "metric-cards", cells, 7);
    ui.add_space(8.0);
    ui.label(
        RichText::new(format!(
            "{} on {} {}. Fills at the next open, stop counted first when stop and target share a candle, fees {:.3}% a side, slippage {} bps, funding {:.5}%/h. Sharpe, Sortino and Calmar are annualized from per-candle equity and only shown once the candles cover 7 days (pick 1h or 4h).",
            t.preset().name,
            t.coin,
            t.interval,
            t.cfg.fees.taker * 100.0,
            t.cfg.slippage_bps,
            t.cfg.funding_per_hour * 100.0
        ))
        .color(DIM)
        .size(11.5),
    );
}

/// One mesh for the area between a line and `base`: two vertices per point,
/// two triangles per step.
fn fill_mesh(pts: &[Pos2], base: f32, fill: Color32) -> egui::Mesh {
    let mut mesh = egui::Mesh::default();
    for p in pts {
        mesh.colored_vertex(*p, fill);
        mesh.colored_vertex(Pos2::new(p.x, base), fill);
    }
    for k in 0..pts.len().saturating_sub(1) as u32 {
        let (a, b) = (2 * k, 2 * k + 2);
        mesh.add_triangle(a, a + 1, b);
        mesh.add_triangle(b, a + 1, b + 1);
    }
    mesh
}

/// Keeps a line drawable at pixel width `cols`: when there are more than
/// `2 * cols` points, each pixel column keeps only its lowest and highest point
/// (in drawing order). The first and last points are always kept.
fn reduce_columns(pts: &[Pos2], cols: usize) -> Vec<Pos2> {
    if pts.len() <= 2 * cols.max(1) {
        return pts.to_vec();
    }
    let left = pts[0].x;
    let col = |p: &Pos2| (p.x - left).max(0.0) as usize;
    let mut out = Vec::with_capacity(2 * cols + 2);
    let mut start = 0;
    while start < pts.len() {
        let c = col(&pts[start]);
        let end = start + pts[start..].iter().take_while(|p| col(p) == c).count();
        let group = &pts[start..end];
        let lo = group
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.y.total_cmp(&b.1.y));
        let hi = group
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.y.total_cmp(&b.1.y));
        if let (Some((i, _)), Some((j, _))) = (lo, hi) {
            let (first, second) = (i.min(j), i.max(j));
            out.push(group[first]);
            if second != first {
                out.push(group[second]);
            }
        }
        start = end;
    }
    if out.first() != pts.first() {
        out.insert(0, pts[0]);
    }
    if out.last() != pts.last() {
        out.push(pts[pts.len() - 1]);
    }
    out
}

/// A line over the candle range with min / max labels and the first / last date.
fn series(
    ui: &mut Ui,
    t: &Terminal,
    values: &[f64],
    label: &str,
    fmt_v: impl Fn(f64) -> String,
    below_zero: bool,
) {
    let size = Vec2::new(ui.available_width(), ui.available_height().max(120.0));
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 4.0, CELL);
    p.text(
        rect.left_top() + Vec2::new(12.0, 9.0),
        Align2::LEFT_TOP,
        label,
        FontId::proportional(11.5),
        MUTED,
    );
    if values.len() < 2 {
        return;
    }
    let plot = Rect::from_min_max(
        rect.left_top() + Vec2::new(12.0, 30.0),
        rect.right_bottom() - Vec2::new(86.0, 24.0),
    );
    let (mut lo, mut hi) = values
        .iter()
        .filter(|v| v.is_finite())
        .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    if below_zero {
        hi = hi.max(0.0);
    }
    if hi - lo < 1e-9 {
        lo -= 1.0;
        hi += 1.0;
    }
    let y = |v: f64| plot.bottom() - ((v - lo) / (hi - lo)) as f32 * plot.height();
    let x = |i: usize| plot.left() + i as f32 / (values.len() - 1) as f32 * plot.width();
    let pts: Vec<Pos2> = values
        .iter()
        .enumerate()
        .filter(|(_, v)| v.is_finite())
        .map(|(i, v)| Pos2::new(x(i), y(*v)))
        .collect();
    let last = *values.last().unwrap_or(&0.0);
    let first = values[0];
    let color = if below_zero {
        RED
    } else if last >= first {
        GREEN
    } else {
        RED
    };
    let base = if below_zero { y(0.0) } else { plot.bottom() };
    let fill = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 22);
    let pts = reduce_columns(&pts, plot.width().max(1.0) as usize);
    p.add(Shape::mesh(fill_mesh(&pts, base, fill)));
    p.add(Shape::line(pts, Stroke::new(1.5, color)));
    for v in [hi, lo] {
        p.hline(plot.x_range(), y(v), Stroke::new(1.0, GRID));
        p.text(
            Pos2::new(plot.right() + 8.0, y(v)),
            Align2::LEFT_CENTER,
            fmt_v(v),
            FontId::monospace(10.5),
            MUTED,
        );
    }
    let bars = t.bt_bars();
    if let (Some(a), Some(b)) = (bars.first(), bars.get(values.len() - 1)) {
        for (pos, ms, align) in [
            (plot.left_bottom(), a.t_ms, Align2::LEFT_TOP),
            (plot.right_bottom(), b.t_ms, Align2::RIGHT_TOP),
        ] {
            p.text(
                pos + Vec2::new(0.0, 6.0),
                align,
                format!("{} {}", fmt::date(ms), fmt::hm(ms)),
                FontId::monospace(10.5),
                DIM,
            );
        }
    }
}

fn histogram(ui: &mut Ui, t: &Terminal) {
    let Some(r) = t.report.as_ref() else { return };
    let bins = stats::pnl_histogram(r, t.cfg.start_equity, 16);
    let size = Vec2::new(ui.available_width(), ui.available_height().max(120.0));
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 4.0, CELL);
    p.text(
        rect.left_top() + Vec2::new(12.0, 9.0),
        Align2::LEFT_TOP,
        "Trade returns, share of equity per trade",
        FontId::proportional(11.5),
        MUTED,
    );
    let most = bins.iter().map(|b| b.2).max().unwrap_or(0);
    if most == 0 {
        return;
    }
    let plot = Rect::from_min_max(
        rect.left_top() + Vec2::new(12.0, 48.0),
        rect.right_bottom() - Vec2::new(12.0, 24.0),
    );
    let w = plot.width() / bins.len() as f32;
    for (k, (lo, hi, n)) in bins.iter().enumerate() {
        let h = *n as f32 / most as f32 * plot.height();
        let mid = (lo + hi) / 2.0;
        let bar = Rect::from_min_max(
            Pos2::new(plot.left() + k as f32 * w + 2.0, plot.bottom() - h),
            Pos2::new(plot.left() + (k + 1) as f32 * w - 2.0, plot.bottom()),
        );
        p.rect_filled(
            bar,
            2.0,
            if mid >= 0.0 { GREEN } else { RED }.gamma_multiply(0.8),
        );
        if *n > 0 {
            p.text(
                bar.center_top() - Vec2::new(0.0, 3.0),
                Align2::CENTER_BOTTOM,
                n.to_string(),
                FontId::monospace(10.0),
                MUTED,
            );
        }
    }
    if let (Some(a), Some(b)) = (bins.first(), bins.last()) {
        for (pos, v, align) in [
            (plot.left_bottom(), a.0, Align2::LEFT_TOP),
            (plot.right_bottom(), b.1, Align2::RIGHT_TOP),
        ] {
            p.text(
                pos + Vec2::new(0.0, 6.0),
                align,
                format!("{:+.2}%", v * 100.0),
                FontId::monospace(10.5),
                DIM,
            );
        }
    }
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn monthly(ui: &mut Ui, t: &Terminal) {
    let Some(r) = t.report.as_ref() else { return };
    let rows = stats::monthly(r, t.bt_bars(), t.cfg.start_equity);
    let mut years: Vec<i32> = rows.iter().map(|m| m.0).collect();
    years.dedup();
    egui::Grid::new("monthly")
        .spacing([4.0, 4.0])
        .show(ui, |ui| {
            ui.label("");
            for m in MONTHS {
                ui.label(RichText::new(m).color(MUTED).size(11.5));
            }
            ui.end_row();
            for y in years {
                ui.label(RichText::new(y.to_string()).color(MUTED).monospace());
                for m in 1..=12u32 {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(64.0, 26.0), Sense::hover());
                    match rows.iter().find(|r| r.0 == y && r.1 == m) {
                        Some((_, _, ret)) => {
                            let c = signed(*ret);
                            let a = (ret.abs() * 4_000.0).clamp(18.0, 90.0) as u8;
                            ui.painter().rect_filled(
                                rect,
                                3.0,
                                Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a),
                            );
                            ui.painter().text(
                                rect.center(),
                                Align2::CENTER_CENTER,
                                format!("{:+.2}%", ret * 100.0),
                                FontId::monospace(11.0),
                                TEXT,
                            );
                        }
                        None => {
                            ui.painter().rect_filled(rect, 3.0, CELL);
                        }
                    }
                }
                ui.end_row();
            }
        });
    ui.add_space(6.0);
    ui.label(
        RichText::new("Only months inside the loaded candles are shown. Load a longer interval for more months.")
            .color(DIM)
            .size(11.5),
    );
}

fn trades(ui: &mut Ui, t: &Terminal) {
    let Some(r) = t.report.as_ref() else { return };
    let bars = t.bt_bars();
    egui::ScrollArea::vertical().show(ui, |ui| {
        egui::Grid::new("trades")
            .num_columns(8)
            .striped(true)
            .spacing([22.0, 4.0])
            .show(ui, |ui| {
                for h in [
                    "Entry (UTC)",
                    "Side",
                    "Entry px",
                    "Exit px",
                    "Exit",
                    "Fees",
                    "Net",
                    "R",
                ] {
                    ui.label(RichText::new(h).color(MUTED).size(11.5));
                }
                ui.end_row();
                for tr in r.trades.iter().rev().take(300) {
                    let Some(b) = bars.get(tr.entry_idx) else {
                        continue;
                    };
                    ui.label(
                        RichText::new(format!("{} {}", fmt::date(b.t_ms), fmt::hm(b.t_ms)))
                            .monospace(),
                    );
                    ui.label(format!("{:?}", tr.side));
                    ui.label(RichText::new(fmt::px(tr.entry_px)).monospace());
                    ui.label(RichText::new(fmt::px(tr.exit_px)).monospace());
                    ui.label(RichText::new(format!("{:?}", tr.reason)).color(MUTED));
                    ui.label(RichText::new(fmt::usd(tr.fees)).monospace().color(MUTED));
                    ui.label(
                        RichText::new(fmt::usd(tr.pnl))
                            .monospace()
                            .color(signed(tr.pnl)),
                    );
                    ui.label(RichText::new(format!("{:+.2}", tr.r)).monospace());
                    ui.end_row();
                }
            });
    });
}

/// Full-screen Results view: the same tabs with more room.
pub fn show_full(ui: &mut Ui, t: &mut Terminal) {
    full_page(ui, |ui| {
        let mut tab = t.builder.tab;
        tab_bar(ui, &mut tab);
        t.builder.tab = tab;
        ui.add_space(10.0);
        body(ui, t, tab);
    });
}

/// A full-screen page: the background over the whole panel, however short
/// the content, with a 16 px margin.
pub(crate) fn full_page<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    egui::Frame::new().fill(BG).inner_margin(16).show(ui, |ui| {
        ui.set_min_size(ui.available_size());
        add(ui)
    })
}

/// Metric cards in a grid of `cols` columns: label on top, value below. A
/// card's accessible name is its label, and hovering it shows its explanation.
pub(crate) fn card_grid(ui: &mut Ui, id: &str, cells: Vec<(&str, (String, Color32))>, cols: usize) {
    let gap = 8.0;
    let w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).max(90.0);
    egui::Grid::new(id).spacing([gap, gap]).show(ui, |ui| {
        for (k, (label, (value, color))) in cells.into_iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 56.0), Sense::hover());
            resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, label));
            if let Some(text) = crate::help::card(label) {
                resp.on_hover_text(text);
            }
            let p = ui.painter();
            p.rect_filled(rect, 4.0, CELL);
            p.text(
                rect.left_top() + Vec2::new(12.0, 11.0),
                Align2::LEFT_TOP,
                label,
                FontId::proportional(10.5),
                MUTED,
            );
            p.text(
                rect.left_top() + Vec2::new(12.0, 28.0),
                Align2::LEFT_TOP,
                value,
                FontId::monospace(15.0),
                color,
            );
            if (k + 1) % cols == 0 {
                ui.end_row();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page fills its whole panel with the background, even with one
    /// short line of content.
    #[test]
    fn a_full_page_fills_the_panel_below_short_content() {
        use egui_kittest::Harness;
        let mut h = Harness::builder()
            .with_size(Vec2::new(800.0, 600.0))
            .build_ui_state(
                |ui, got: &mut (Rect, Rect)| {
                    let space = ui.available_rect_before_wrap();
                    let page = full_page(ui, |ui| {
                        ui.label("No backtest yet");
                    });
                    *got = (space, page.response.rect);
                },
                (Rect::NOTHING, Rect::NOTHING),
            );
        h.run();
        let (space, page) = *h.state();
        assert!(space.height() > 500.0, "{space:?}");
        assert_eq!(page, space);
    }

    fn wave(n: usize, width: f32) -> Vec<Pos2> {
        (0..n)
            .map(|i| {
                let y = ((i as f32) * 0.37).sin() * 40.0 + (i % 7) as f32;
                Pos2::new(10.0 + i as f32 / (n - 1) as f32 * width, y)
            })
            .collect()
    }

    #[test]
    fn short_lines_are_untouched() {
        let pts = wave(100, 80.0);
        assert_eq!(reduce_columns(&pts, 80), pts);
    }

    #[test]
    fn reduction_bounds_length_and_keeps_extremes() {
        let pts = wave(5000, 300.0);
        let out = reduce_columns(&pts, 300);
        assert!(out.len() <= 2 * 300 + 2, "got {}", out.len());
        assert_eq!(out.first(), pts.first());
        assert_eq!(out.last(), pts.last());
        let ext = |v: &[Pos2]| {
            v.iter()
                .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)))
        };
        assert_eq!(ext(&out), ext(&pts));
        assert!(out.windows(2).all(|w| w[0].x <= w[1].x));
    }

    #[test]
    fn fill_mesh_has_two_vertices_per_point() {
        let pts = wave(10, 50.0);
        let m = fill_mesh(&pts, 100.0, Color32::WHITE);
        assert_eq!(m.vertices.len(), 20);
        assert_eq!(m.indices.len(), 9 * 6);
        assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()));
    }
}
