// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Monte Carlo and Stress test tabs of the results drawer.

use eframe::egui::{
    self, Align2, Color32, DragValue, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, Vec2,
};
use kronos_backtest::montecarlo::{McConfig, McResult, Method};
use kronos_backtest::robustness::{DEFAULT_IN_SAMPLE, Slice};

use crate::app::Terminal;
use crate::guide::{hover, hover_or};
use crate::results::{CELL, card_grid, signed};
use crate::{fmt, theme::*};

const PATH_CHOICES: [usize; 4] = [1_000, 5_000, 10_000, 50_000];

pub fn monte_carlo(ui: &mut Ui, t: &mut Terminal) {
    controls(ui, t);
    ui.add_space(8.0);
    t.ensure_mc();
    let Some(mc) = t.mc.as_ref() else {
        ui.label(
            RichText::new(
                "Monte Carlo needs at least 2 trades. Load more candles (1h or 4h) or loosen the entry.",
            )
            .color(MUTED),
        );
        return;
    };
    cards(ui, mc);
    ui.add_space(8.0);
    let h = ui.available_height().clamp(180.0, 420.0);
    let w = ui.available_width();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        fan(ui, mc, Vec2::new((w * 0.64).floor(), h));
        hist(ui, &side_chart(mc), Vec2::new(ui.available_width(), h));
    });
    ui.add_space(6.0);
    let backtest_trades = t.report.as_ref().map_or(0, |r| r.trades.len());
    let how = method_caption(
        mc.method,
        mc.trades_per_path,
        backtest_trades,
        t.mc_cfg.skip_frac,
        mc.block_len,
    );
    ui.label(
        RichText::new(format!(
            "{} paths of {} trades each, compounding each trade's return on the equity before it. {how}{} Missed trades count as no trade. Seeded, so the same settings give the same numbers.",
            mc.sims,
            mc.trades_per_path,
            block_note(mc.block_len)
        ))
        .color(DIM)
        .size(11.5),
    );
}

/// What the chosen method does, in one sentence. The Shuffle claim that every
/// path ends at the same return only holds when each path uses all the
/// backtest's trades and none are missed.
fn method_caption(
    method: Method,
    trades_per_path: usize,
    backtest_trades: usize,
    skip_frac: f64,
    block_len: usize,
) -> &'static str {
    let skipping = skip_frac.is_finite() && skip_frac > 0.0;
    // One block covering every trade of a full-length path: each path is the
    // real sequence started at a different trade.
    let whole_list = block_len >= trades_per_path && trades_per_path == backtest_trades;
    match method {
        Method::Bootstrap => {
            "Bootstrap draws trades at random with repeats, so some paths get more winners and some more losers."
        }
        Method::Blocks if whole_list && !skipping => {
            "Blocks with a block as long as the whole trade list: each path is the same trades started at a different point, so every path ends at the same return. Pick a shorter block to see the returns vary."
        }
        Method::Blocks => {
            "Blocks draws runs of consecutive trades at random with repeats, so losing streaks up to the block length stay together. It matters when losses come in clusters."
        }
        Method::Shuffle if skipping => {
            "Shuffle uses the same trades in a random order, but missed trades make the final returns vary."
        }
        Method::Shuffle if trades_per_path < backtest_trades => {
            "Each Shuffle path is a random sample of N of the M trades in random order, so final returns vary."
        }
        Method::Shuffle => {
            "Shuffle keeps the exact same trades in a random order, so every path ends at the same return. Only the drawdowns and streaks change."
        }
    }
}

/// Text of the block length box: 0 means the automatic length.
fn block_text(v: f64) -> String {
    if v < 1.0 {
        "auto".into()
    } else {
        format!("{v:.0}")
    }
}

/// " Block length: 8 trades." for Blocks, nothing for the other methods.
fn block_note(block_len: usize) -> String {
    match block_len {
        0 => String::new(),
        1 => " Block length: 1 trade.".to_string(),
        n => format!(" Block length: {n} trades."),
    }
}

/// Trades per block, shown only while Blocks is selected.
fn block_control(ui: &mut Ui, c: &mut McConfig) {
    ui.add_space(6.0);
    hover(label(ui, "Block"), "Block");
    let mut len = c.block_len.unwrap_or(0);
    let r = ui.add(
        DragValue::new(&mut len)
            .range(0..=200)
            .speed(0.2)
            .custom_formatter(|v, _| block_text(v)),
    );
    let r = hover_or(
        r,
        "Block",
        "Trades in a row per block. 0 = auto: about the square root of the trade count, between 2 and 20. Capped at the number of trades.",
    );
    if r.changed() {
        c.block_len = (len > 0).then_some(len);
    }
}

/// The config being edited, kept in egui memory, next to the last value of
/// `Terminal::mc_cfg` it was synced with.
#[derive(Clone, Debug, PartialEq)]
struct PendingMc {
    pending: McConfig,
    committed: McConfig,
}

impl PendingMc {
    fn new(live: &McConfig) -> Self {
        Self {
            pending: live.clone(),
            committed: live.clone(),
        }
    }

    /// If the live config changed elsewhere (preset or market switch), drop the stale edit.
    fn reconciled(self, live: &McConfig) -> Self {
        if self.committed == *live {
            self
        } else {
            Self::new(live)
        }
    }

    /// Returns the new state and the config to commit, if any. Nothing commits
    /// while a pointer button is down, so a drag commits once on release.
    fn committed_if_idle(self, pointer_down: bool) -> (Self, Option<McConfig>) {
        if pointer_down || self.pending == self.committed {
            return (self, None);
        }
        let cfg = self.pending.clone();
        (Self::new(&cfg), Some(cfg))
    }
}

fn controls(ui: &mut Ui, t: &mut Terminal) {
    let id = egui::Id::unique("kronos-mc-pending-cfg");
    let stored: Option<PendingMc> = ui.data_mut(|d| d.get_temp(id));
    let mut state = stored
        .unwrap_or_else(|| PendingMc::new(&t.mc_cfg))
        .reconciled(&t.mc_cfg);
    controls_row(ui, &mut state.pending);
    let down = ui.input(|i| i.pointer.any_down());
    let (state, commit) = state.committed_if_idle(down);
    if let Some(cfg) = commit {
        t.mc_cfg = cfg;
    }
    ui.data_mut(|d| d.insert_temp(id, state));
}

fn controls_row(ui: &mut Ui, c: &mut McConfig) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        hover(label(ui, "Method"), "Method");
        for (m, name, tip) in [
            (
                Method::Bootstrap,
                "Bootstrap",
                "Draw trades at random with repeats. Final returns vary.",
            ),
            (
                Method::Blocks,
                "Blocks",
                "Draw runs of consecutive trades, so losing streaks stay together. Final returns usually vary.",
            ),
            (
                Method::Shuffle,
                "Shuffle",
                "Same trades in random order. Shows drawdown and streak risk. Final returns only match when each path uses every trade and none are missed.",
            ),
        ] {
            let r = ui.selectable_label(c.method == m, name);
            if hover_or(r, &format!("Method > {name}"), tip).clicked() {
                c.method = m;
            }
        }
        if c.method == Method::Blocks {
            block_control(ui, c);
        }
        ui.add_space(12.0);
        hover(label(ui, "Paths"), "Paths");
        for n in PATH_CHOICES {
            let text = format!("{}K", n / 1_000);
            if hover(ui.selectable_label(c.sims == n, text), "Paths").clicked() {
                c.sims = n;
            }
        }
        ui.add_space(12.0);
        hover(label(ui, "Trades per path"), "Trades per path");
        let mut horizon = c.horizon.unwrap_or(0);
        let r = ui.add(
            DragValue::new(&mut horizon)
                .range(0..=kronos_backtest::montecarlo::MAX_HORIZON)
                .speed(1.0)
                .custom_formatter(|v, _| {
                    if v < 1.0 {
                        "same".into()
                    } else {
                        format!("{v:.0}")
                    }
                }),
        );
        let r = hover_or(
            r,
            "Trades per path",
            "0 = as many as the backtest had. Shuffle can't go above that.",
        );
        if r.changed() {
            c.horizon = (horizon > 0).then_some(horizon);
        }
        ui.add_space(12.0);
        hover(label(ui, "Ruin at"), "Ruin at");
        let mut ruin = c.ruin_dd * 100.0;
        let r = ui.add(
            DragValue::new(&mut ruin)
                .range(5.0..=100.0)
                .speed(0.5)
                .suffix("% DD"),
        );
        let r = hover_or(
            r,
            "Ruin at",
            "A path counts as ruined once it falls this far from a peak.",
        );
        if r.changed() {
            c.ruin_dd = ruin / 100.0;
        }
        ui.add_space(12.0);
        hover(label(ui, "Missed trades"), "Missed trades");
        let mut skip = c.skip_frac * 100.0;
        let r = ui.add(
            DragValue::new(&mut skip)
                .range(0.0..=90.0)
                .speed(0.5)
                .suffix("%"),
        );
        let r = hover_or(
            r,
            "Missed trades",
            "Share of trades you'd miss in real life: asleep, alert late, no fill.",
        );
        if r.changed() {
            c.skip_frac = skip / 100.0;
        }
        ui.add_space(12.0);
        if hover_or(ui.button("Re-roll"), "Re-roll", "New random seed").clicked() {
            c.seed = c
                .seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
        }
    });
}

/// A Stress test label with its explanation on hover.
fn stress_hover(resp: egui::Response, name: &str) {
    hover(resp, &format!("Stress test > {name}"));
}

fn label(ui: &mut Ui, s: &str) -> egui::Response {
    ui.label(RichText::new(s).color(MUTED).size(11.5))
}

fn pct(x: f64) -> String {
    format!("{:+.2}%", x * 100.0)
}

fn cards(ui: &mut Ui, mc: &McResult) {
    card_grid(ui, "mc-cards", card_cells(mc), 5);
}

type Cell = (&'static str, (String, Color32));

fn dd_cell(x: f64) -> (String, Color32) {
    (
        format!("{:.2}%", x * 100.0),
        if x > 0.0 { RED } else { TEXT },
    )
}

fn ruin_cell(mc: &McResult) -> (String, Color32) {
    (
        format!(
            "{:.1}% at {:.0}% DD",
            mc.prob_ruin * 100.0,
            mc.ruin_dd * 100.0
        ),
        if mc.prob_ruin > 0.0 { RED } else { TEXT },
    )
}

/// How the real trade order ranks against the simulated ones. Few paths with a
/// smaller drawdown than the real run means the real order was kind.
fn rank_cell(mc: &McResult) -> (String, Color32) {
    let rank = mc.actual_dd_rank;
    if rank.is_finite() {
        (
            format!("deeper than {:.0}% of paths", rank * 100.0),
            if rank < 0.2 { GOLD } else { TEXT },
        )
    } else {
        ("n/a".to_string(), TEXT)
    }
}

fn streak_cell(trades: f64) -> (String, Color32) {
    (format!("{trades:.0} trades"), RED)
}

/// The ten cards. When every path ends at the same return (Shuffle of all the
/// trades) the return spread would be one number three times, so that layout
/// shows the drawdown spread instead: the part that does change.
fn card_cells(mc: &McResult) -> Vec<Cell> {
    if mc.finals_identical() {
        same_final_cells(mc)
    } else {
        spread_cells(mc)
    }
}

fn same_final_cells(mc: &McResult) -> Vec<Cell> {
    let fin = mc.final_return.p50;
    vec![
        ("FINAL RETURN, EVERY PATH", (pct(fin), signed(fin))),
        ("MILD MAX DD (5%)", dd_cell(mc.max_drawdown.p5)),
        ("MEDIAN MAX DD", dd_cell(mc.max_drawdown.p50)),
        ("BAD MAX DD (95%)", dd_cell(mc.max_drawdown.p95)),
        ("WORST MAX DD", dd_cell(mc.worst_drawdown)),
        ("RISK OF RUIN", ruin_cell(mc)),
        ("MEDIAN LOSS STREAK", streak_cell(mc.loss_streak.p50)),
        ("LOSS STREAK (95%)", streak_cell(mc.loss_streak.p95)),
        ("BACKTEST MAX DD, BY TRADE", dd_cell(mc.actual_max_dd)),
        ("BACKTEST DD vs SIMS", rank_cell(mc)),
    ]
}

fn spread_cells(mc: &McResult) -> Vec<Cell> {
    let loss = mc.prob_loss;
    let ret = |x: f64| (pct(x), signed(x));
    vec![
        ("MEDIAN RETURN", ret(mc.final_return.p50)),
        ("BAD CASE (5%)", ret(mc.final_return.p5)),
        ("GOOD CASE (95%)", ret(mc.final_return.p95)),
        (
            "CHANCE OF LOSS",
            (
                format!("{:.1}%", loss * 100.0),
                if loss > 0.0 { RED } else { TEXT },
            ),
        ),
        ("RISK OF RUIN", ruin_cell(mc)),
        ("MEDIAN MAX DD", dd_cell(mc.max_drawdown.p50)),
        ("BAD MAX DD (95%)", dd_cell(mc.max_drawdown.p95)),
        ("LOSS STREAK (95%)", streak_cell(mc.loss_streak.p95)),
        ("BACKTEST RETURN", ret(mc.actual_return)),
        ("BACKTEST DD vs SIMS", rank_cell(mc)),
    ]
}

fn ret_pct(m: f64) -> f64 {
    (m - 1.0) * 100.0
}

/// Y range in percent for the fan: only the plotted part of the real path counts.
fn fan_range(mc: &McResult, n: usize) -> (f64, f64) {
    let all = mc
        .bands
        .iter()
        .flat_map(|b| [b[0], b[4]])
        .chain(mc.actual_path.iter().take(n).copied())
        .map(ret_pct);
    let (mut lo, mut hi) = all.fold((0.0_f64, 0.0_f64), |(a, b), v| (a.min(v), b.max(v)));
    if hi - lo < 1e-9 {
        lo -= 1.0;
        hi += 1.0;
    }
    (lo, hi)
}

/// One mesh for a whole band: two vertices (top, bottom) per step and two triangles per gap.
fn band_mesh(edges: impl Iterator<Item = (Pos2, Pos2)>, color: Color32) -> egui::Mesh {
    let mut mesh = egui::Mesh::default();
    for (top, bottom) in edges {
        mesh.colored_vertex(top, color);
        mesh.colored_vertex(bottom, color);
    }
    let steps = mesh.vertices.len() / 2;
    for k in 1..steps as u32 {
        let (t0, b0, t1, b1) = (2 * k - 2, 2 * k - 1, 2 * k, 2 * k + 1);
        mesh.add_triangle(t0, b0, t1);
        mesh.add_triangle(b0, b1, t1);
    }
    mesh
}

/// Percentile fan of equity per trade, with the real trade order on top.
fn fan(ui: &mut Ui, mc: &McResult, size: Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 4.0, CELL);
    p.text(
        rect.left_top() + Vec2::new(12.0, 9.0),
        Align2::LEFT_TOP,
        "Equity paths, return per trade",
        FontId::proportional(11.5),
        MUTED,
    );
    legend(p, rect);
    let n = mc.bands.len();
    if n < 2 {
        return;
    }
    let plot = Rect::from_min_max(
        rect.left_top() + Vec2::new(12.0, 32.0),
        rect.right_bottom() - Vec2::new(72.0, 24.0),
    );
    let ret = ret_pct;
    let (lo, hi) = fan_range(mc, n);
    let y = |v: f64| plot.bottom() - ((v - lo) / (hi - lo)) as f32 * plot.height();
    let x = |i: usize| plot.left() + i as f32 / (n - 1) as f32 * plot.width();
    p.hline(plot.x_range(), y(0.0), Stroke::new(1.0, LINE));
    let tint = |a: u8| Color32::from_rgba_unmultiplied(SIGNAL.r(), SIGNAL.g(), SIGNAL.b(), a);
    for (lo_k, hi_k, alpha) in [(0, 4, 26), (1, 3, 50)] {
        let edges = mc.bands.iter().enumerate().map(|(i, b)| {
            (
                Pos2::new(x(i), y(ret(b[hi_k]))),
                Pos2::new(x(i), y(ret(b[lo_k]))),
            )
        });
        p.add(Shape::mesh(band_mesh(edges, tint(alpha))));
    }
    let line = |vals: Vec<Pos2>, c: Color32| Shape::line(vals, Stroke::new(1.6, c));
    p.add(line(
        (0..n)
            .map(|i| Pos2::new(x(i), y(ret(mc.bands[i][2]))))
            .collect(),
        SIGNAL,
    ));
    let real: Vec<Pos2> = mc
        .actual_path
        .iter()
        .take(n)
        .enumerate()
        .map(|(i, m)| Pos2::new(x(i), y(ret(*m))))
        .collect();
    p.add(line(real, GOLD));
    for v in [hi, 0.0, lo] {
        p.text(
            Pos2::new(plot.right() + 8.0, y(v)),
            Align2::LEFT_CENTER,
            format!("{v:+.1}%"),
            FontId::monospace(10.5),
            MUTED,
        );
    }
    for (pos, s, align) in [
        (plot.left_bottom(), "trade 0".to_string(), Align2::LEFT_TOP),
        (
            plot.right_bottom(),
            format!("trade {}", n - 1),
            Align2::RIGHT_TOP,
        ),
    ] {
        p.text(
            pos + Vec2::new(0.0, 6.0),
            align,
            s,
            FontId::monospace(10.5),
            DIM,
        );
    }
}

fn legend(p: &egui::Painter, rect: Rect) {
    let tint = |a: u8| Color32::from_rgba_unmultiplied(SIGNAL.r(), SIGNAL.g(), SIGNAL.b(), a);
    let items = [
        ("this backtest", GOLD),
        ("median", SIGNAL),
        ("25 to 75%", tint(90)),
        ("5 to 95%", tint(45)),
    ];
    let mut x = rect.right() - 12.0;
    for (name, color) in items {
        let g = p.layout_no_wrap(name.into(), FontId::proportional(10.5), MUTED);
        x -= g.size().x;
        let pos = Pos2::new(x, rect.top() + 10.0);
        p.galley(pos, g, MUTED);
        x -= 14.0;
        p.rect_filled(
            Rect::from_center_size(Pos2::new(x + 5.0, rect.top() + 16.5), Vec2::new(10.0, 4.0)),
            1.0,
            color,
        );
        x -= 12.0;
    }
}

/// What the chart beside the fan shows.
struct SideChart<'a> {
    title: &'static str,
    /// `(lo, hi, count)` buckets, values as fractions.
    bins: &'a [(f64, f64, usize)],
    /// The backtest's own value, drawn as a gold line.
    marker: f64,
    /// Drawdowns are all red; returns are green above zero and red below.
    all_red: bool,
    signed_labels: bool,
}

/// Final returns when they differ between paths; max drawdowns when every path
/// ends at the same return and a return histogram would be one solid bar.
fn side_chart(mc: &McResult) -> SideChart<'_> {
    if mc.finals_identical() {
        SideChart {
            title: "Max drawdown, all paths",
            bins: &mc.dd_hist,
            marker: mc.actual_max_dd,
            all_red: true,
            signed_labels: false,
        }
    } else {
        SideChart {
            title: "Final return, all paths",
            bins: &mc.final_hist,
            marker: mc.actual_return,
            all_red: false,
            signed_labels: true,
        }
    }
}

/// Histogram across all paths, with the backtest marked.
fn hist(ui: &mut Ui, chart: &SideChart, size: Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 4.0, CELL);
    p.text(
        rect.left_top() + Vec2::new(12.0, 9.0),
        Align2::LEFT_TOP,
        chart.title,
        FontId::proportional(11.5),
        MUTED,
    );
    let bins = chart.bins;
    let most = bins.iter().map(|b| b.2).max().unwrap_or(0);
    let (Some(first), Some(last)) = (bins.first(), bins.last()) else {
        return;
    };
    if most == 0 {
        return;
    }
    let plot = Rect::from_min_max(
        rect.left_top() + Vec2::new(12.0, 32.0),
        rect.right_bottom() - Vec2::new(12.0, 24.0),
    );
    let (lo, hi) = (first.0, last.1);
    let span = (hi - lo).max(1e-12);
    let w = plot.width() / bins.len() as f32;
    for (k, (a, b, n)) in bins.iter().enumerate() {
        let h = *n as f32 / most as f32 * plot.height();
        let bar = Rect::from_min_max(
            Pos2::new(plot.left() + k as f32 * w + 1.0, plot.bottom() - h),
            Pos2::new(plot.left() + (k + 1) as f32 * w - 1.0, plot.bottom()),
        );
        let green = !chart.all_red && (a + b) / 2.0 >= 0.0;
        let c = if green { GREEN } else { RED };
        p.rect_filled(bar, 1.0, c.gamma_multiply(0.75));
    }
    if bins.len() > 1 {
        let ax = plot.left() + ((chart.marker - lo) / span) as f32 * plot.width();
        if (plot.left()..=plot.right()).contains(&ax) {
            p.vline(ax, plot.y_range(), Stroke::new(1.5, GOLD));
        }
    }
    let label = |v: f64| {
        if chart.signed_labels {
            pct(v)
        } else {
            format!("{:.2}%", v * 100.0)
        }
    };
    for (pos, v, align) in [
        (plot.left_bottom(), lo, Align2::LEFT_TOP),
        (plot.right_bottom(), hi, Align2::RIGHT_TOP),
    ] {
        p.text(
            pos + Vec2::new(0.0, 6.0),
            align,
            label(v),
            FontId::monospace(10.5),
            DIM,
        );
    }
}

pub fn robustness(ui: &mut Ui, t: &Terminal) {
    let Some(rb) = t.robust.as_ref() else {
        return;
    };
    let bars = t.bt_bars();
    let cut = bars.get(rb.split.cut_idx).map_or("n/a".into(), |b| {
        format!("{} {}", fmt::date(b.t_ms), fmt::hm(b.t_ms))
    });
    let r = ui.label(RichText::new("Out of sample").color(TEXT).size(13.0));
    stress_hover(r, "Out of sample");
    let (in_pct, out_pct) = split_pcts();
    ui.label(
        RichText::new(format!(
            "First {in_pct}% of the candles vs the last {out_pct}% (from {cut} UTC). Tune on the first part, then check the second. An edge that only lives in the first part is usually curve-fit. Trades count in the part where they were entered."
        ))
        .color(DIM)
        .size(11.5),
    );
    ui.add_space(4.0);
    split_table(ui, &rb.split.in_sample, &rb.split.out_of_sample);
    let verdict = split_verdict(&rb.split.in_sample, &rb.split.out_of_sample);
    ui.label(RichText::new(verdict.0).color(verdict.1).size(12.0));

    ui.add_space(14.0);
    let r = ui.label(RichText::new("Cost stress").color(TEXT).size(13.0));
    stress_hover(r, "Cost stress");
    ui.label(
        RichText::new(
            "The same rules with fees and slippage doubled and tripled. Real fills are often worse than the model.",
        )
        .color(DIM)
        .size(11.5),
    );
    ui.add_space(4.0);
    egui::Grid::new("stress")
        .num_columns(5)
        .striped(true)
        .spacing([28.0, 4.0])
        .show(ui, |ui| {
            for h in ["Costs", "Trades", "Win rate", "Avg R", "Net P&L"] {
                stress_hover(label(ui, h), h);
            }
            ui.end_row();
            for s in &rb.stress {
                let m = &s.metrics;
                ui.label(RichText::new(format!("{:.0}x", s.mult)).monospace());
                ui.label(RichText::new(m.trades.to_string()).monospace());
                ui.label(RichText::new(format!("{:.1}%", m.win_rate * 100.0)).monospace());
                ui.label(
                    RichText::new(format!("{:+.2} R", m.expectancy_r))
                        .monospace()
                        .color(signed(m.expectancy_r)),
                );
                ui.label(
                    RichText::new(fmt::usd(m.net_pnl))
                        .monospace()
                        .color(signed(m.net_pnl)),
                );
                ui.end_row();
            }
        });
    let pnl = |k: usize| rb.stress.get(k).map(|s| s.metrics.net_pnl);
    if let (Some(a), Some(b)) = (pnl(0), pnl(1)) {
        let v = if a > 0.0 && b <= 0.0 {
            Some(("Thin edge: double the costs and the profit is gone.", GOLD))
        } else if a > 0.0 {
            Some(("Still profitable with double costs.", GREEN))
        } else {
            None
        };
        if let Some((s, c)) = v {
            ui.label(RichText::new(s).color(c).size(12.0));
        }
    }
}

/// In sample and out of sample percentages, from the split the app uses.
fn split_pcts() -> (u32, u32) {
    let ins = (DEFAULT_IN_SAMPLE * 100.0).round() as u32;
    (ins, 100 - ins)
}

fn split_verdict(ins: &Slice, oos: &Slice) -> (String, Color32) {
    if oos.trades < 5 {
        return (
            format!(
                "Only {} trades out of sample: too few to judge.",
                oos.trades
            ),
            DIM,
        );
    }
    match (ins.expectancy_r > 0.0, oos.expectancy_r > 0.0) {
        (true, false) => (
            "Edge disappears out of sample. Likely curve-fit.".into(),
            RED,
        ),
        (true, true) => ("Positive in both parts.".into(), GREEN),
        (false, true) => (
            "Positive only in the later part. The earlier part had no edge.".into(),
            GOLD,
        ),
        (false, false) => ("No edge in either part.".into(), MUTED),
    }
}

fn split_table(ui: &mut Ui, ins: &Slice, oos: &Slice) {
    let pf = |s: &Slice| match s.profit_factor {
        // + 0.0 turns -0.0 into 0.0.
        Some(v) if v.is_finite() => format!("{:.2}", v + 0.0),
        Some(_) => "n/a".into(),
        None if s.trades > 0 => "no losses".into(),
        None => "n/a".into(),
    };
    type Row<'a> = (&'a str, Box<dyn Fn(&Slice) -> (String, Color32)>);
    let rows: Vec<Row> = vec![
        ("Trades", Box::new(|s| (s.trades.to_string(), TEXT))),
        (
            "Win rate",
            Box::new(|s| (format!("{:.1}%", s.win_rate * 100.0), TEXT)),
        ),
        (
            "Avg R",
            Box::new(|s| (format!("{:+.2} R", s.expectancy_r), signed(s.expectancy_r))),
        ),
        (
            "Net P&L",
            Box::new(|s| (fmt::usd(s.net_pnl), signed(s.net_pnl))),
        ),
        ("Profit factor", Box::new(move |s| (pf(s), TEXT))),
        (
            "Max DD (closed trades)",
            Box::new(|s| (format!("{:.2}%", s.max_drawdown * 100.0), RED)),
        ),
    ];
    egui::Grid::new("split")
        .num_columns(3)
        .striped(true)
        .spacing([28.0, 4.0])
        .show(ui, |ui| {
            label(ui, "");
            let (in_pct, out_pct) = split_pcts();
            stress_hover(label(ui, &format!("In sample ({in_pct}%)")), "In sample");
            let r = label(ui, &format!("Out of sample ({out_pct}%)"));
            stress_hover(r, "Out of sample");
            ui.end_row();
            for (name, f) in &rows {
                stress_hover(label(ui, name), name);
                for s in [ins, oos] {
                    let (v, c) = f(s);
                    ui.label(RichText::new(v).monospace().color(c));
                }
                ui.end_row();
            }
        });
}

#[cfg(test)]
#[path = "results_mc_tests.rs"]
mod tests;
