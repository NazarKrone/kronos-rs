// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Robustness checks: an in-sample / out-of-sample split and a cost stress test.
//! Both answer one question: is this backtest skill or luck?

use crate::{Config, Metrics, Report, Trade, max_drawdown, run_with};
use kronos_core::{Bar, Evaluation, Preset};

/// Default stress multipliers applied to fees and slippage (1.0 = as configured).
pub const DEFAULT_STRESS: [f64; 3] = [1.0, 2.0, 3.0];
/// Default share of bars kept in sample, as a fraction in 0..1 (0.7 = 70 %).
pub const DEFAULT_IN_SAMPLE: f64 = 0.7;

/// Summary of the trades that entered inside one part of the data.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slice {
    /// Number of trades (count).
    pub trades: usize,
    /// Number of trades with pnl above zero (count).
    pub wins: usize,
    /// Wins divided by trades, fraction in 0..1.
    pub win_rate: f64,
    /// Sum of trade P&L in USD.
    pub net_pnl: f64,
    /// Mean R multiple per trade (R = P&L / planned risk, unitless).
    pub expectancy_r: f64,
    /// Gross wins / gross losses (ratio); `None` when there were no losing trades.
    pub profit_factor: Option<f64>,
    /// Largest peak-to-trough fall of the trade-by-trade equity path, positive fraction of the peak.
    pub max_drawdown: f64,
}

/// An in-sample / out-of-sample partition of a report's trades.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Split {
    /// First bar index (0-based) of the out-of-sample part.
    pub cut_idx: usize,
    /// Trades with `entry_idx < cut_idx`.
    pub in_sample: Slice,
    /// Trades with `entry_idx >= cut_idx`.
    pub out_of_sample: Slice,
}

/// Result of re-running a backtest with fees and slippage scaled by `mult`.
#[derive(Clone, Debug)]
pub struct Stress {
    /// Multiplier applied to taker fee, maker fee and slippage (1.0 = unchanged).
    pub mult: f64,
    /// Metrics of the stressed run (P&L in USD, drawdown as fraction).
    pub metrics: Metrics,
    /// Last equity value of the stressed run in USD (start equity when no bars).
    pub final_equity: f64,
}

fn finite(x: f64) -> f64 {
    if x.is_finite() { x } else { 0.0 }
}

/// Summarise `trades`, with the equity path starting at `equity_before` USD.
fn summarise(trades: &[Trade], equity_before: f64) -> Slice {
    let n = trades.len();
    if n == 0 {
        return Slice::default();
    }
    let gross_win: f64 = trades.iter().filter(|t| t.pnl > 0.0).map(|t| t.pnl).sum();
    let gross_loss: f64 = trades.iter().filter(|t| t.pnl <= 0.0).map(|t| -t.pnl).sum();
    let wins = trades.iter().filter(|t| t.pnl > 0.0).count();
    let path: Vec<f64> = std::iter::once(equity_before)
        .chain(trades.iter().scan(equity_before, |eq, t| {
            *eq += t.pnl;
            Some(*eq)
        }))
        .collect();
    Slice {
        trades: n,
        wins,
        win_rate: finite(wins as f64 / n as f64),
        net_pnl: finite(trades.iter().map(|t| t.pnl).sum()),
        expectancy_r: finite(trades.iter().map(|t| t.r).sum::<f64>() / n as f64),
        profit_factor: (gross_loss > 0.0)
            .then(|| gross_win / gross_loss)
            .filter(|p| p.is_finite()),
        max_drawdown: finite(max_drawdown(&path)),
    }
}

/// Split `report` at `round(bars_len * in_sample_frac)` (fraction clamped to 0.1..=0.9).
/// `start_equity` is the account size in USD before the first trade.
pub fn split(report: &Report, bars_len: usize, in_sample_frac: f64, start_equity: f64) -> Split {
    let frac = if in_sample_frac.is_finite() {
        in_sample_frac.clamp(0.1, 0.9)
    } else {
        DEFAULT_IN_SAMPLE
    };
    let cut_idx = (bars_len as f64 * frac).round() as usize;
    let (ins, oos): (Vec<Trade>, Vec<Trade>) = report
        .trades
        .iter()
        .cloned()
        .partition(|t| t.entry_idx < cut_idx);
    let in_sample = summarise(&ins, start_equity);
    let oos_start = start_equity + ins.iter().map(|t| t.pnl).sum::<f64>();
    Split {
        cut_idx,
        in_sample,
        out_of_sample: summarise(&oos, oos_start),
    }
}

/// Re-run the backtest once per multiplier in `mults`, scaling taker fee, maker fee and
/// `slippage_bps` by it. `cfg` is never modified.
pub fn cost_stress(
    preset: &Preset,
    ev: &Evaluation,
    bars: &[Bar],
    cfg: &Config,
    mults: &[f64],
) -> Vec<Stress> {
    mults
        .iter()
        .map(|&mult| {
            let mut c = cfg.clone();
            c.fees.taker *= mult;
            c.fees.maker *= mult;
            c.slippage_bps *= mult;
            let r = run_with(preset, ev, bars, &c);
            Stress {
                mult,
                final_equity: r.equity.last().copied().map_or(cfg.start_equity, finite),
                metrics: r.metrics,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ExitReason;
    use kronos_core::Side;

    fn trade(pnl: f64, entry_idx: usize) -> Trade {
        Trade {
            side: Side::Long,
            signal_idx: entry_idx.saturating_sub(1),
            entry_idx,
            exit_idx: entry_idx + 1,
            entry_px: 100.0,
            exit_px: 100.0,
            qty: 1.0,
            fees: 0.0,
            funding: 0.0,
            pnl,
            r: pnl / 10.0,
            reason: ExitReason::Target,
        }
    }

    fn rep(trades: Vec<Trade>) -> Report {
        Report {
            trades,
            equity: vec![],
            metrics: Metrics::default(),
        }
    }

    #[test]
    fn trades_split_at_the_cut() {
        let r = rep(vec![
            trade(10.0, 5),
            trade(-5.0, 69),
            trade(7.0, 70),
            trade(3.0, 90),
        ]);
        let s = split(&r, 100, 0.7, 1000.0);
        assert_eq!(s.cut_idx, 70);
        assert_eq!(s.in_sample.trades, 2);
        assert_eq!(s.out_of_sample.trades, 2);
        assert!((s.in_sample.net_pnl - 5.0).abs() < 1e-12);
        assert!((s.out_of_sample.net_pnl - 10.0).abs() < 1e-12);
        assert!((s.in_sample.win_rate - 0.5).abs() < 1e-12);
        assert!((s.in_sample.expectancy_r - 0.25).abs() < 1e-12);
    }

    #[test]
    fn frac_is_clamped() {
        let r = rep(vec![]);
        assert_eq!(split(&r, 100, 0.0, 1.0).cut_idx, 10);
        assert_eq!(split(&r, 100, 5.0, 1.0).cut_idx, 90);
        assert_eq!(split(&r, 100, f64::NAN, 1.0).cut_idx, 70);
    }

    #[test]
    fn empty_slices_are_zero() {
        let s = split(&rep(vec![trade(4.0, 1)]), 100, 0.7, 1000.0);
        assert_eq!(s.out_of_sample, Slice::default());
        assert!(s.out_of_sample.profit_factor.is_none());
    }

    #[test]
    fn profit_factor_none_without_losses_and_ratio_with() {
        let r = rep(vec![trade(6.0, 1), trade(4.0, 2), trade(-5.0, 80)]);
        let s = split(&r, 100, 0.7, 1000.0);
        assert!(s.in_sample.profit_factor.is_none());
        assert_eq!(s.out_of_sample.profit_factor, Some(0.0));
        let r2 = rep(vec![trade(6.0, 1), trade(4.0, 2), trade(-5.0, 3)]);
        let pf = split(&r2, 100, 0.7, 1000.0).in_sample.profit_factor;
        assert!((pf.unwrap() - 2.0).abs() < 1e-12);
    }

    #[test]
    fn drawdown_inside_slice() {
        // Path: 1000, 1100, 990, 1040 -> peak 1100, trough 990 = 0.1.
        let r = rep(vec![trade(100.0, 1), trade(-110.0, 2), trade(50.0, 3)]);
        let s = split(&r, 100, 0.7, 1000.0);
        assert!((s.in_sample.max_drawdown - 0.1).abs() < 1e-12);
    }

    #[test]
    fn oos_drawdown_starts_from_equity_before_slice() {
        // In-sample nets +100, so OOS path starts at 1100: 1100 -> 990 = 0.1.
        let r = rep(vec![trade(100.0, 1), trade(-110.0, 80)]);
        let s = split(&r, 100, 0.7, 1000.0);
        assert!((s.out_of_sample.max_drawdown - 0.1).abs() < 1e-12);
    }

    fn bars() -> Vec<Bar> {
        (0..600)
            .map(|i| {
                let x = i as f64;
                let c = 100.0 + 8.0 * (x / 15.0).sin() + 2.0 * (x / 4.0).sin();
                let o = 100.0 + 8.0 * ((x - 1.0) / 15.0).sin() + 2.0 * ((x - 1.0) / 4.0).sin();
                Bar::ohlcv(
                    1_764_000_000_000 + i * 60_000,
                    o,
                    o.max(c) + 0.6,
                    o.min(c) - 0.6,
                    c,
                    10.0,
                )
            })
            .collect()
    }

    fn setup() -> (Preset, Evaluation, Vec<Bar>, Config) {
        let p = Preset::example_band_reclaim("BTC");
        let b = bars();
        let ev = p.evaluate(&p.check().unwrap(), &b);
        (p, ev, b, Config::default())
    }

    #[test]
    fn stress_mult_one_matches_plain_run() {
        let (p, ev, b, cfg) = setup();
        let plain = run_with(&p, &ev, &b, &cfg);
        let out = cost_stress(&p, &ev, &b, &cfg, &DEFAULT_STRESS);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].metrics.trades, plain.metrics.trades);
        assert_eq!(out[0].metrics.net_pnl, plain.metrics.net_pnl);
        assert_eq!(out[0].final_equity, *plain.equity.last().unwrap());
    }

    #[test]
    fn higher_costs_never_raise_net_pnl() {
        let (p, ev, b, cfg) = setup();
        let out = cost_stress(&p, &ev, &b, &cfg, &DEFAULT_STRESS);
        assert!(
            out[0].metrics.trades > 0,
            "synthetic bars produced no trades"
        );
        assert!(out[1].metrics.net_pnl <= out[0].metrics.net_pnl);
        assert!(out[2].metrics.net_pnl <= out[1].metrics.net_pnl);
    }

    #[test]
    fn stress_leaves_input_cfg_unchanged() {
        let (p, ev, b, cfg) = setup();
        let before = cfg.clone();
        let _ = cost_stress(&p, &ev, &b, &cfg, &[5.0]);
        assert_eq!(cfg.fees.taker, before.fees.taker);
        assert_eq!(cfg.fees.maker, before.fees.maker);
        assert_eq!(cfg.slippage_bps, before.slippage_bps);
    }

    #[test]
    fn stress_on_no_bars_reports_start_equity() {
        let (p, ev, _, cfg) = setup();
        let out = cost_stress(&p, &ev, &[], &cfg, &[1.0]);
        assert_eq!(out[0].final_equity, cfg.start_equity);
    }
}
