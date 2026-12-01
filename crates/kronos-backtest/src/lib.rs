// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Bar-replay backtester with the honest defaults:
//! - a signal on bar `i`'s close fills at bar `i + 1`'s open, never the same bar;
//! - if the stop and target are both inside one bar, the stop is assumed first;
//! - a gap through the stop fills at the open, not at the stop;
//! - taker fees on both legs, slippage on both legs, hourly funding while held.

pub mod montecarlo;
pub mod robustness;
pub mod stats;

use kronos_core::{
    Bar, Compiled, Evaluation, FeeModel, Preset, Side,
    exchange::{round_price_perp, round_size},
    size_position,
};
use serde::{Deserialize, Serialize};

const MS_PER_HOUR: f64 = 3_600_000.0;
const MS_PER_DAY: i64 = 86_400_000;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub start_equity: f64,
    pub fees: FeeModel,
    pub slippage_bps: f64,
    /// Funding paid by longs per hour as a fraction of notional (negative = longs receive).
    pub funding_per_hour: f64,
    pub sz_decimals: u32,
}

impl Default for Config {
    fn default() -> Self {
        // 0.01% per 8 h baseline, paid hourly on Hyperliquid.
        Self {
            start_equity: 10_000.0,
            fees: FeeModel::default(),
            slippage_bps: 2.0,
            funding_per_hour: 0.0001 / 8.0,
            sz_decimals: 5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitReason {
    Stop,
    Target,
    /// Stop and target both inside one bar; booked as the stop.
    StopSameBarAsTarget,
    Timeout,
    EndOfData,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Trade {
    pub side: Side,
    pub signal_idx: usize,
    pub entry_idx: usize,
    pub exit_idx: usize,
    pub entry_px: f64,
    pub exit_px: f64,
    pub qty: f64,
    pub fees: f64,
    pub funding: f64,
    pub pnl: f64,
    /// Net P&L divided by the dollar risk planned at entry.
    pub r: f64,
    pub reason: ExitReason,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Metrics {
    pub trades: usize,
    pub wins: usize,
    pub win_rate: f64,
    pub net_pnl: f64,
    pub fees: f64,
    pub funding: f64,
    /// `None` when there were no losing trades.
    pub profit_factor: Option<f64>,
    pub expectancy_r: f64,
    pub max_drawdown: f64,
    pub avg_bars_held: f64,
    /// Win rate needed to break even given this run's average win and loss.
    pub breakeven_win_rate: f64,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub trades: Vec<Trade>,
    /// Equity after each bar (marked to close).
    pub equity: Vec<f64>,
    pub metrics: Metrics,
}

struct Open {
    side: Side,
    signal_idx: usize,
    entry_idx: usize,
    entry_px: f64,
    qty: f64,
    stop: f64,
    target: f64,
    risk_usd: f64,
    entry_fee: f64,
}

pub fn run(preset: &Preset, compiled: &Compiled, bars: &[Bar], cfg: &Config) -> Report {
    let ev = preset.evaluate(compiled, bars);
    run_with(preset, &ev, bars, cfg)
}

/// Same as [`run`] with a precomputed evaluation (the terminal reuses it for drawing).
pub fn run_with(preset: &Preset, ev: &Evaluation, bars: &[Bar], cfg: &Config) -> Report {
    let slip = cfg.slippage_bps / 10_000.0;
    let mut equity = cfg.start_equity;
    let mut curve = Vec::with_capacity(bars.len());
    let mut trades = Vec::new();
    let mut open: Option<Open> = None;
    let mut last_exit: Option<usize> = None;
    let (mut day, mut day_start_eq) = (i64::MIN, equity);

    for i in 0..bars.len() {
        let bar = &bars[i];
        let today = bar.t_ms.div_euclid(MS_PER_DAY);
        if today != day {
            day = today;
            day_start_eq = equity;
        }

        // 1) Enter at this bar's open on the previous bar's signal.
        let cooled = last_exit.is_none_or(|x| i > x.saturating_add(preset.risk.cooldown_bars));
        let day_ok = equity > day_start_eq * (1.0 - preset.risk.daily_loss_stop);
        if open.is_none()
            && i > 0
            && ev.signal[i - 1]
            && cooled
            && day_ok
            && ev.atr[i - 1].is_finite()
        {
            let s = preset.side.sign();
            let entry_px = round_price_perp(bar.open * (1.0 + s * slip), cfg.sz_decimals);
            let a = ev.atr[i - 1];
            let stop = entry_px - s * preset.exit.stop_atr * a;
            let target = entry_px + s * preset.exit.target_atr * a;
            let qty = round_size(
                size_position(equity, entry_px, stop, cfg.fees.taker + slip, &preset.risk),
                cfg.sz_decimals,
            );
            if qty > 0.0 {
                let entry_fee = entry_px * qty * cfg.fees.taker;
                open = Some(Open {
                    side: preset.side,
                    signal_idx: i - 1,
                    entry_idx: i,
                    entry_px,
                    qty,
                    stop,
                    target,
                    risk_usd: ((entry_px - stop).abs()
                        + (cfg.fees.taker + slip) * (entry_px + stop))
                        * qty,
                    entry_fee,
                });
            }
        }

        // 2) Manage the open trade inside this bar.
        if let Some(pos) = &open {
            let s = pos.side.sign();
            let (hit_stop, hit_tgt) = match pos.side {
                Side::Long => (bar.low <= pos.stop, bar.high >= pos.target),
                Side::Short => (bar.high >= pos.stop, bar.low <= pos.target),
            };
            let gapped_stop = i > pos.entry_idx && (bar.open - pos.stop) * s <= 0.0;
            let gapped_tgt = i > pos.entry_idx && (bar.open - pos.target) * s >= 0.0;
            let exit = if gapped_stop {
                Some((bar.open, ExitReason::Stop))
            } else if gapped_tgt {
                Some((bar.open, ExitReason::Target))
            } else if hit_stop && hit_tgt {
                Some((pos.stop, ExitReason::StopSameBarAsTarget))
            } else if hit_stop {
                Some((pos.stop, ExitReason::Stop))
            } else if hit_tgt {
                Some((pos.target, ExitReason::Target))
            } else if i + 1 - pos.entry_idx >= preset.exit.max_bars {
                Some((bar.close, ExitReason::Timeout))
            } else if i + 1 == bars.len() {
                Some((bar.close, ExitReason::EndOfData))
            } else {
                None
            };
            if let Some((raw_px, reason)) = exit {
                let exit_px = round_price_perp(raw_px * (1.0 - s * slip), cfg.sz_decimals);
                let fees = pos.entry_fee + exit_px * pos.qty * cfg.fees.taker;
                // Close-based exits happen at the end of the bar; intra-bar ones are dated at its open.
                let at_close = matches!(reason, ExitReason::Timeout | ExitReason::EndOfData);
                let exit_t = bar.t_ms + if at_close { bar_ms(bars, i) } else { 0 };
                let hours = (exit_t - bars[pos.entry_idx].t_ms) as f64 / MS_PER_HOUR;
                let funding = s * pos.entry_px * pos.qty * cfg.funding_per_hour * hours.max(0.0);
                let gross = s * (exit_px - pos.entry_px) * pos.qty;
                let pnl = gross - fees - funding;
                equity += pnl;
                trades.push(Trade {
                    side: pos.side,
                    signal_idx: pos.signal_idx,
                    entry_idx: pos.entry_idx,
                    exit_idx: i,
                    entry_px: pos.entry_px,
                    exit_px,
                    qty: pos.qty,
                    fees,
                    funding,
                    pnl,
                    r: if pos.risk_usd > 0.0 {
                        pnl / pos.risk_usd
                    } else {
                        0.0
                    },
                    reason,
                });
                open = None;
                last_exit = Some(i);
            }
        }

        let mark = open.as_ref().map_or(0.0, |p| {
            p.side.sign() * (bar.close - p.entry_px) * p.qty - p.entry_fee
        });
        curve.push(equity + mark);
    }

    let metrics = metrics(&trades, &curve);
    Report {
        trades,
        equity: curve,
        metrics,
    }
}

fn metrics(trades: &[Trade], curve: &[f64]) -> Metrics {
    let n = trades.len();
    if n == 0 {
        return Metrics {
            max_drawdown: max_drawdown(curve),
            ..Metrics::default()
        };
    }
    let wins: Vec<f64> = trades
        .iter()
        .filter(|t| t.pnl > 0.0)
        .map(|t| t.pnl)
        .collect();
    let losses: Vec<f64> = trades
        .iter()
        .filter(|t| t.pnl <= 0.0)
        .map(|t| -t.pnl)
        .collect();
    let gross_win: f64 = wins.iter().sum();
    let gross_loss: f64 = losses.iter().sum();
    let avg = |v: &[f64]| {
        if v.is_empty() {
            0.0
        } else {
            v.iter().sum::<f64>() / v.len() as f64
        }
    };
    let (aw, al) = (avg(&wins), avg(&losses));
    Metrics {
        trades: n,
        wins: wins.len(),
        win_rate: wins.len() as f64 / n as f64,
        net_pnl: trades.iter().map(|t| t.pnl).sum(),
        fees: trades.iter().map(|t| t.fees).sum(),
        funding: trades.iter().map(|t| t.funding).sum(),
        profit_factor: (gross_loss > 0.0).then(|| gross_win / gross_loss),
        expectancy_r: trades.iter().map(|t| t.r).sum::<f64>() / n as f64,
        max_drawdown: max_drawdown(curve),
        avg_bars_held: trades
            .iter()
            .map(|t| (t.exit_idx + 1 - t.entry_idx) as f64)
            .sum::<f64>()
            / n as f64,
        breakeven_win_rate: if aw + al > 0.0 { al / (aw + al) } else { 0.0 },
    }
}

/// Length of bar `i` in ms, taken from its neighbours (0 for a single bar).
fn bar_ms(bars: &[Bar], i: usize) -> i64 {
    match (bars.get(i + 1), i.checked_sub(1).and_then(|p| bars.get(p))) {
        (Some(next), _) => next.t_ms - bars[i].t_ms,
        (None, Some(prev)) => bars[i].t_ms - prev.t_ms,
        _ => 0,
    }
}

/// Largest peak-to-trough fall as a fraction of the peak.
pub fn max_drawdown(curve: &[f64]) -> f64 {
    let mut peak = f64::MIN;
    let mut worst: f64 = 0.0;
    for &v in curve {
        peak = peak.max(v);
        if peak > 0.0 {
            worst = worst.max((peak - v) / peak);
        }
    }
    worst
}

#[cfg(test)]
mod tests {
    use super::*;
    use kronos_core::graph::{Graph, Node, Op};
    use kronos_core::{ExitPolicy, PRESET_FORMAT_TAG, RiskPolicy};

    const T0: i64 = 1_764_000_000_000;

    /// Preset whose only condition is a Const node, so the signal is fully controlled.
    fn always(value: f64) -> Preset {
        Preset {
            format_tag: PRESET_FORMAT_TAG,
            name: "t".into(),
            coin: "T".into(),
            interval: "1m".into(),
            side: Side::Long,
            conditions: vec!["go".into()],
            exit: ExitPolicy {
                atr_len: 1,
                stop_atr: 1.0,
                target_atr: 1.0,
                max_bars: 50,
            },
            risk: RiskPolicy {
                risk_per_trade: 0.01,
                max_leverage: 10.0,
                max_notional_usd: 1e9,
                daily_loss_stop: 1.0,
                cooldown_bars: 100,
            },
            graph: Graph {
                nodes: vec![Node {
                    id: "go".into(),
                    op: Op::Const { value },
                    inputs: vec![],
                    label: String::new(),
                    pos: [0.0; 2],
                }],
            },
        }
    }

    fn cfg() -> Config {
        Config {
            start_equity: 10_000.0,
            fees: FeeModel {
                taker: 0.0,
                maker: 0.0,
            },
            slippage_bps: 0.0,
            funding_per_hour: 0.0,
            sz_decimals: 6,
        }
    }

    fn bar(i: i64, o: f64, h: f64, l: f64, c: f64) -> Bar {
        Bar::ohlcv(T0 + i * 60_000, o, h, l, c, 1.0)
    }

    fn go(p: &Preset, bars: &[Bar], c: &Config) -> Report {
        let compiled = p.check().unwrap();
        run(p, &compiled, bars, c)
    }

    #[test]
    fn enters_on_next_bar_open_not_signal_bar() {
        // Bar 0: range 2 => ATR 2. Bar 1 opens at 100 => stop 98, target 102.
        let bars = [
            bar(0, 100.0, 101.0, 99.0, 100.0),
            bar(1, 100.0, 103.0, 99.5, 102.5),
        ];
        let r = go(&always(1.0), &bars, &cfg());
        assert_eq!(r.trades.len(), 1);
        let t = &r.trades[0];
        assert_eq!((t.signal_idx, t.entry_idx), (0, 1));
        assert_eq!(t.reason, ExitReason::Target);
        assert!((t.exit_px - 102.0).abs() < 1e-9);
    }

    #[test]
    fn huge_cooldown_does_not_overflow() {
        let mut p = always(1.0);
        p.risk.cooldown_bars = usize::MAX;
        let bars = [
            bar(0, 100.0, 101.0, 99.0, 100.0),
            bar(1, 100.0, 103.0, 99.5, 102.5),
            bar(2, 100.0, 103.0, 99.5, 102.5),
        ];
        let compiled = p.graph.compile().unwrap();
        let r = run(&p, &compiled, &bars, &cfg());
        assert_eq!(r.trades.len(), 1);
    }

    #[test]
    fn stop_wins_when_both_inside_one_bar() {
        let bars = [
            bar(0, 100.0, 101.0, 99.0, 100.0),
            bar(1, 100.0, 103.0, 97.0, 100.0),
        ];
        let t = &go(&always(1.0), &bars, &cfg()).trades[0];
        assert_eq!(t.reason, ExitReason::StopSameBarAsTarget);
        assert!(t.pnl < 0.0);
    }

    #[test]
    fn gap_through_stop_fills_at_open() {
        let bars = [
            bar(0, 100.0, 101.0, 99.0, 100.0),
            bar(1, 100.0, 100.5, 99.5, 100.0),
            bar(2, 95.0, 96.0, 94.0, 95.5),
        ];
        let t = &go(&always(1.0), &bars, &cfg()).trades[0];
        assert_eq!(t.reason, ExitReason::Stop);
        assert!(
            (t.exit_px - 95.0).abs() < 1e-9,
            "filled at {} instead of the gap open",
            t.exit_px
        );
    }

    #[test]
    fn fees_and_funding_reduce_pnl() {
        let bars = [
            bar(0, 100.0, 101.0, 99.0, 100.0),
            bar(1, 100.0, 103.0, 99.5, 102.5),
        ];
        let clean = go(&always(1.0), &bars, &cfg()).trades[0].pnl;
        let mut c = cfg();
        c.fees = FeeModel::default();
        c.slippage_bps = 2.0;
        let costly = go(&always(1.0), &bars, &c).trades[0].pnl;
        assert!(costly < clean);
    }

    #[test]
    fn no_signal_no_trades() {
        let bars = [
            bar(0, 100.0, 101.0, 99.0, 100.0),
            bar(1, 100.0, 103.0, 99.5, 102.5),
        ];
        let r = go(&always(0.0), &bars, &cfg());
        assert!(r.trades.is_empty());
        assert_eq!(r.equity.len(), 2);
    }

    #[test]
    fn funding_covers_the_whole_hold() {
        // 1h bars, entry at bar 1 open, timeout at bar 2 close = 2 hours held.
        let h = 3_600_000;
        let b = |i: i64, c: f64| Bar::ohlcv(T0 + i * h, 100.0, 100.5, 99.5, c, 1.0);
        let mut p = always(1.0);
        p.exit.max_bars = 2;
        p.exit.stop_atr = 50.0;
        p.exit.target_atr = 50.0;
        let mut c = cfg();
        c.funding_per_hour = 0.001;
        let t = &go(
            &p,
            &[b(0, 100.0), b(1, 100.0), b(2, 100.0), b(3, 100.0)],
            &c,
        )
        .trades[0];
        assert_eq!(t.reason, ExitReason::Timeout);
        assert!((t.funding - 0.001 * 2.0 * t.entry_px * t.qty).abs() < 1e-9);
    }

    #[test]
    fn metrics_round_trip_with_no_losses() {
        let m = Metrics {
            profit_factor: None,
            ..Metrics::default()
        };
        let back: Metrics = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert!(back.profit_factor.is_none());
    }

    #[test]
    fn drawdown_math() {
        assert!((max_drawdown(&[100.0, 120.0, 90.0, 130.0]) - 0.25).abs() < 1e-12);
    }
}
