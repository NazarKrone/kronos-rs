// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Summary statistics for a finished backtest.
//!
//! Equity convention (see `run_with` in `lib.rs`): `Report::equity` gets one
//! entry per bar, so `equity.len() == bars.len()`. `equity[i]` is the account
//! value marked at bar `i`'s close: realised P&L plus the open position's
//! unrealised P&L at that close.

use crate::{Report, Trade};
use kronos_core::Bar;

const MS_PER_DAY: i64 = 86_400_000;
const MS_PER_YEAR: i64 = 365 * 24 * 3_600 * 1_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    /// (final equity - start equity) / start equity, as a fraction.
    pub total_return: f64,
    /// Annualised from per-bar equity returns. `None` with fewer than 2 returns or zero deviation.
    pub sharpe: Option<f64>,
    /// Annualised. Downside deviation is taken over all bars. `None` when it is zero.
    pub sortino: Option<f64>,
    /// Annualised return divided by max drawdown. `None` when max drawdown is zero.
    pub calmar: Option<f64>,
    /// Largest peak-to-trough fall, as a positive fraction.
    pub max_drawdown: f64,
    /// Mean trade return (fraction) of winning trades (pnl > 0).
    pub avg_win_pct: Option<f64>,
    /// Mean trade return (fraction, negative) of the other trades (pnl <= 0).
    pub avg_loss_pct: Option<f64>,
    /// Mean trade return over all trades.
    pub expectancy_pct: Option<f64>,
    /// Mean holding time in ms, from entry bar open to exit bar open plus one bar.
    pub avg_duration_ms: Option<f64>,
    pub max_win_streak: usize,
    pub max_loss_streak: usize,
}

/// Computes the summary statistics.
///
/// `bar_ms` is the candle length in milliseconds. Annualisation uses
/// `bars_per_year = 365 * 24 * 3600 * 1000 / bar_ms`. Returns are scaled
/// linearly over the sample span, not compounded. Missing or non-finite
/// inputs give `None` or `0.0`, never `NaN`.
pub fn compute(report: &Report, bars: &[Bar], start_equity: f64, bar_ms: i64) -> Stats {
    let final_equity = report.equity.last().copied().unwrap_or(start_equity);
    let total_return = fraction_change(start_equity, final_equity);
    let dd = drawdown_curve(&report.equity);
    let max_drawdown = dd.iter().fold(0.0_f64, |m, &d| m.max(-d));
    let (sharpe, sortino) = ratio_stats(&bar_returns(&report.equity), bar_ms);
    let calmar = calmar(total_return, max_drawdown, bars, bar_ms);

    let rets = trade_returns(report, start_equity);
    let wins: Vec<f64> = report
        .trades
        .iter()
        .zip(&rets)
        .filter(|(t, _)| t.pnl > 0.0)
        .map(|(_, &r)| r)
        .collect();
    let losses: Vec<f64> = report
        .trades
        .iter()
        .zip(&rets)
        .filter(|(t, _)| t.pnl <= 0.0)
        .map(|(_, &r)| r)
        .collect();
    let durations: Vec<f64> = report
        .trades
        .iter()
        .filter_map(|t| {
            let entry = bars.get(t.entry_idx)?;
            let exit = bars.get(t.exit_idx)?;
            Some((exit.t_ms - entry.t_ms + bar_ms) as f64)
        })
        .collect();
    let (max_win_streak, max_loss_streak) = streaks(&report.trades);

    Stats {
        total_return,
        sharpe,
        sortino,
        calmar,
        max_drawdown,
        avg_win_pct: mean(&wins),
        avg_loss_pct: mean(&losses),
        expectancy_pct: mean(&rets),
        avg_duration_ms: mean(&durations),
        max_win_streak,
        max_loss_streak,
    }
}

/// Drawdown at each equity point, as a fraction <= 0 (0 at a new high).
///
/// The output has the same length as `equity`. An empty input gives an empty output.
pub fn drawdown_curve(equity: &[f64]) -> Vec<f64> {
    let mut peak = f64::NEG_INFINITY;
    equity
        .iter()
        .map(|&v| {
            peak = peak.max(v);
            if peak > 0.0 {
                finite_or_zero((v - peak) / peak)
            } else {
                0.0
            }
        })
        .collect()
}

/// Histogram of per-trade returns (fraction of equity before each trade).
///
/// Returns `bins` buckets as `(lo, hi, count)` spanning the min to the max
/// return. The last bucket's `hi` is the max exactly. Returns an empty Vec
/// when there are no trades or `bins` is 0. When every return is equal, it
/// returns one bucket. The counts sum to the number of trades.
pub fn pnl_histogram(report: &Report, start_equity: f64, bins: usize) -> Vec<(f64, f64, usize)> {
    let rets = trade_returns(report, start_equity);
    if rets.is_empty() || bins == 0 {
        return Vec::new();
    }
    let lo = rets.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = rets.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if hi <= lo {
        return vec![(lo, hi, rets.len())];
    }
    let width = (hi - lo) / bins as f64;
    let mut counts = vec![0_usize; bins];
    for r in rets {
        // The max return lands exactly on `bins`, so clamp it into the last bucket.
        let idx = (((r - lo) / width) as usize).min(bins - 1);
        counts[idx] += 1;
    }
    counts
        .into_iter()
        .enumerate()
        .map(|(k, count)| {
            let a = lo + k as f64 * width;
            let b = if k + 1 == bins {
                hi
            } else {
                lo + (k + 1) as f64 * width
            };
            (a, b, count)
        })
        .collect()
}

/// One row per UTC calendar month that has bars: `(year, month, return)`.
///
/// The return is the equity change from the end of the previous month (or
/// `start_equity` for the first month) to the last bar of this month. Bars
/// are assumed to be in chronological order.
pub fn monthly(report: &Report, bars: &[Bar], start_equity: f64) -> Vec<(i32, u32, f64)> {
    let mut out = Vec::new();
    let mut prev_end = start_equity;
    let mut month_end = start_equity;
    let mut current: Option<(i32, u32)> = None;
    for (bar, &eq) in bars.iter().zip(&report.equity) {
        let key = year_month(bar.t_ms);
        if current != Some(key) {
            if let Some((y, m)) = current {
                out.push((y, m, fraction_change(prev_end, month_end)));
                prev_end = month_end;
            }
            current = Some(key);
        }
        month_end = eq;
    }
    if let Some((y, m)) = current {
        out.push((y, m, fraction_change(prev_end, month_end)));
    }
    out
}

/// Fraction change from `from` to `to`. Returns 0.0 when `from` is zero or not finite.
fn fraction_change(from: f64, to: f64) -> f64 {
    if from == 0.0 || !from.is_finite() {
        0.0
    } else {
        finite_or_zero((to - from) / from)
    }
}

fn finite_or_zero(x: f64) -> f64 {
    if x.is_finite() { x } else { 0.0 }
}

fn mean(v: &[f64]) -> Option<f64> {
    if v.is_empty() {
        None
    } else {
        Some(v.iter().sum::<f64>() / v.len() as f64)
    }
}

/// Per-trade return: pnl divided by equity just before that trade.
///
/// Trades are read in order, and equity before each trade is the start
/// equity plus the pnl of every earlier trade. A zero or non-finite
/// denominator gives 0.0.
fn trade_returns(report: &Report, start_equity: f64) -> Vec<f64> {
    let mut equity_before = start_equity;
    report
        .trades
        .iter()
        .map(|t| {
            let ret = finite_or_zero(t.pnl / equity_before);
            equity_before += t.pnl;
            ret
        })
        .collect()
}

/// Per-bar returns `equity[i] / equity[i - 1] - 1`. Non-finite values are skipped.
fn bar_returns(equity: &[f64]) -> Vec<f64> {
    equity
        .windows(2)
        .filter_map(|w| {
            let r = w[1] / w[0] - 1.0;
            r.is_finite().then_some(r)
        })
        .collect()
}

/// Annualised Sharpe and Sortino from per-bar returns.
fn ratio_stats(returns: &[f64], bar_ms: i64) -> (Option<f64>, Option<f64>) {
    if bar_ms <= 0 || returns.is_empty() {
        return (None, None);
    }
    let bars_per_year = MS_PER_YEAR as f64 / bar_ms as f64;
    let annualise = bars_per_year.sqrt();
    let n = returns.len() as f64;
    let mean_r = returns.iter().sum::<f64>() / n;

    let sharpe = if returns.len() < 2 {
        None
    } else {
        let var = returns.iter().map(|&r| (r - mean_r).powi(2)).sum::<f64>() / n;
        let std = var.sqrt();
        (std > 0.0).then(|| mean_r / std * annualise)
    };

    let downside = (returns.iter().map(|&r| r.min(0.0).powi(2)).sum::<f64>() / n).sqrt();
    let sortino = (downside > 0.0).then(|| mean_r / downside * annualise);

    (sharpe, sortino)
}

/// Annualised return (linear scaling over the sample span) divided by max drawdown.
fn calmar(total_return: f64, max_drawdown: f64, bars: &[Bar], bar_ms: i64) -> Option<f64> {
    if max_drawdown <= 0.0 || bar_ms <= 0 {
        return None;
    }
    let first = bars.first()?;
    let last = bars.last()?;
    let span_ms = last.t_ms - first.t_ms + bar_ms;
    if span_ms <= 0 {
        return None;
    }
    let annualised = total_return * (MS_PER_YEAR as f64 / span_ms as f64);
    Some(annualised / max_drawdown)
}

/// Longest run of winning trades and longest run of losing trades.
///
/// A win has pnl > 0. A loss has pnl <= 0, so a zero-pnl trade counts as a loss.
fn streaks(trades: &[Trade]) -> (usize, usize) {
    let (mut win_run, mut loss_run) = (0_usize, 0_usize);
    let (mut best_win, mut best_loss) = (0_usize, 0_usize);
    for t in trades {
        if t.pnl > 0.0 {
            win_run += 1;
            loss_run = 0;
            best_win = best_win.max(win_run);
        } else {
            loss_run += 1;
            win_run = 0;
            best_loss = best_loss.max(loss_run);
        }
    }
    (best_win, best_loss)
}

/// UTC (year, month) for a bar open time in Unix milliseconds.
fn year_month(t_ms: i64) -> (i32, u32) {
    let (y, m, _) = civil_from_days(t_ms.div_euclid(MS_PER_DAY));
    (y as i32, m)
}

/// Converts days since 1970-01-01 into a (year, month 1-12, day 1-31) civil date.
///
/// Howard Hinnant's `civil_from_days` algorithm, which works for any i64 day count.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097; // day of era, 0..=146096
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // year of era, 0..=399
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // day of year from March 1, 0..=365
    let mp = (5 * doy + 2) / 153; // March-based month, 0..=11
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ExitReason, Metrics};
    use kronos_core::Side;

    const T0: i64 = 1_764_000_000_000;
    const HOUR: i64 = 3_600_000;

    #[test]
    fn drawdown_resets_at_each_new_peak() {
        let dd = drawdown_curve(&[174.0, 129.0, 186.0, 193.0, 178.0]);
        let want = [0.0, -45.0 / 174.0, 0.0, 0.0, -15.0 / 193.0];
        for (got, want) in dd.iter().zip(want) {
            assert!((got - want).abs() < 1e-12, "{got} vs {want}");
        }
    }

    /// 2026-01-31 23:00 UTC in Unix ms (day 20484 since epoch, plus 23 hours).
    const JAN31_2300: i64 = 1_769_900_400_000;
    /// 2026-02-01 01:00 UTC in Unix ms (day 20485 since epoch, plus 1 hour).
    const FEB01_0100: i64 = 1_769_907_600_000;

    fn trade(pnl: f64, entry_idx: usize, exit_idx: usize) -> Trade {
        Trade {
            side: Side::Long,
            signal_idx: entry_idx.saturating_sub(1),
            entry_idx,
            exit_idx,
            entry_px: 100.0,
            exit_px: 100.0,
            qty: 1.0,
            fees: 0.0,
            funding: 0.0,
            pnl,
            r: 0.0,
            reason: ExitReason::Target,
        }
    }

    fn report(trades: Vec<Trade>, equity: Vec<f64>) -> Report {
        Report {
            trades,
            equity,
            metrics: Metrics::default(),
        }
    }

    fn hourly_bars(n: usize) -> Vec<Bar> {
        (0..n)
            .map(|i| Bar::ohlcv(T0 + i as i64 * HOUR, 100.0, 101.0, 99.0, 100.0, 1.0))
            .collect()
    }

    fn assert_all_finite(s: &Stats) {
        let fields = [
            s.total_return,
            s.max_drawdown,
            s.sharpe.unwrap_or(0.0),
            s.sortino.unwrap_or(0.0),
            s.calmar.unwrap_or(0.0),
            s.avg_win_pct.unwrap_or(0.0),
            s.avg_loss_pct.unwrap_or(0.0),
            s.expectancy_pct.unwrap_or(0.0),
            s.avg_duration_ms.unwrap_or(0.0),
        ];
        for f in fields {
            assert!(f.is_finite(), "non-finite field in {s:?}");
        }
    }

    #[test]
    fn streaks_count_wins_and_losses() {
        // Wins: 1,2 | losses: -1,-2,-3 | win run of 4 | loss run of 1 at the end.
        let pnls = [1.0, 2.0, -1.0, -2.0, -3.0, 4.0, 5.0, 6.0, 7.0, -1.0];
        let trades: Vec<Trade> = pnls.iter().map(|&p| trade(p, 0, 0)).collect();
        assert_eq!(streaks(&trades), (4, 3));
    }

    #[test]
    fn zero_pnl_counts_as_loss() {
        let trades = [trade(0.0, 0, 0), trade(0.0, 0, 0), trade(5.0, 0, 0)];
        assert_eq!(streaks(&trades), (1, 2));
    }

    #[test]
    fn drawdown_curve_matches_hand_values() {
        let dd = drawdown_curve(&[100.0, 120.0, 90.0, 130.0]);
        let expected = [0.0, 0.0, -0.25, 0.0];
        assert_eq!(dd.len(), expected.len());
        for (got, want) in dd.iter().zip(expected) {
            assert!((got - want).abs() < 1e-12, "got {got}, want {want}");
        }
        assert!(drawdown_curve(&[]).is_empty());
    }

    #[test]
    fn civil_date_conversion_handles_boundaries() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20484), (2026, 1, 31));
        assert_eq!(civil_from_days(20485), (2026, 2, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(year_month(JAN31_2300), (2026, 1));
        assert_eq!(year_month(FEB01_0100), (2026, 2));
    }

    #[test]
    fn monthly_splits_across_month_boundary() {
        let bars = [
            Bar::ohlcv(JAN31_2300, 100.0, 101.0, 99.0, 100.0, 1.0),
            Bar::ohlcv(FEB01_0100, 100.0, 101.0, 99.0, 100.0, 1.0),
        ];
        // Start 10_000. Equity ends January at 10_500 and February at 11_000.
        let rep = report(Vec::new(), vec![10_500.0, 11_000.0]);
        let rows = monthly(&rep, &bars, 10_000.0);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].0, rows[0].1), (2026, 1));
        assert!((rows[0].2 - 0.05).abs() < 1e-12);
        assert_eq!((rows[1].0, rows[1].1), (2026, 2));
        assert!((rows[1].2 - (11_000.0 / 10_500.0 - 1.0)).abs() < 1e-12);
    }

    #[test]
    fn no_trades_gives_no_nan_and_no_ratios_from_trades() {
        let bars = hourly_bars(3);
        let rep = report(Vec::new(), vec![10_000.0; 3]);
        let s = compute(&rep, &bars, 10_000.0, HOUR);
        assert_all_finite(&s);
        assert_eq!(s.total_return, 0.0);
        assert_eq!(s.max_drawdown, 0.0);
        assert_eq!(s.sharpe, None, "flat equity has zero deviation");
        assert_eq!(s.calmar, None);
        assert_eq!(s.avg_win_pct, None);
        assert_eq!(s.avg_loss_pct, None);
        assert_eq!(s.expectancy_pct, None);
        assert_eq!(s.avg_duration_ms, None);
        assert_eq!((s.max_win_streak, s.max_loss_streak), (0, 0));
        assert!(pnl_histogram(&rep, 10_000.0, 5).is_empty());
    }

    #[test]
    fn empty_inputs_do_not_panic() {
        let rep = report(Vec::new(), Vec::new());
        let s = compute(&rep, &[], 10_000.0, HOUR);
        assert_all_finite(&s);
        assert_eq!(s, Stats::default());
        assert!(monthly(&rep, &[], 10_000.0).is_empty());
        assert!(pnl_histogram(&rep, 10_000.0, 3).is_empty());
    }

    #[test]
    fn compute_reports_trade_averages_and_duration() {
        let bars = hourly_bars(6);
        // Trade 1 wins 100 on equity 10_000. Trade 2 loses 50 on equity 10_100.
        let trades = vec![trade(100.0, 1, 2), trade(-50.0, 3, 5)];
        let rep = report(
            trades,
            vec![10_000.0, 10_100.0, 10_100.0, 10_050.0, 10_050.0, 10_050.0],
        );
        let s = compute(&rep, &bars, 10_000.0, HOUR);
        assert!((s.avg_win_pct.unwrap() - 0.01).abs() < 1e-12);
        assert!((s.avg_loss_pct.unwrap() - (-50.0 / 10_100.0)).abs() < 1e-12);
        let expectancy = (0.01 + -50.0 / 10_100.0) / 2.0;
        assert!((s.expectancy_pct.unwrap() - expectancy).abs() < 1e-12);
        // Entry 1 open to exit 2 open plus one bar = 2 hours; entry 3 to exit 5 = 3 hours.
        assert!((s.avg_duration_ms.unwrap() - 2.5 * HOUR as f64).abs() < 1e-6);
        assert_eq!((s.max_win_streak, s.max_loss_streak), (1, 1));
        assert!((s.total_return - 0.005).abs() < 1e-12);
        assert!(s.sharpe.is_some());
        assert!(s.sortino.is_some());
        assert_all_finite(&s);
    }

    #[test]
    fn histogram_counts_sum_to_trade_count() {
        let trades = vec![
            trade(100.0, 0, 0),
            trade(-50.0, 0, 0),
            trade(200.0, 0, 0),
            trade(-30.0, 0, 0),
            trade(10.0, 0, 0),
        ];
        let rep = report(trades, Vec::new());
        let hist = pnl_histogram(&rep, 10_000.0, 3);
        assert_eq!(hist.len(), 3);
        let total: usize = hist.iter().map(|b| b.2).sum();
        assert_eq!(total, 5);
        assert!(hist.first().unwrap().0 <= hist.last().unwrap().1);
    }

    #[test]
    fn histogram_equal_returns_give_one_bucket() {
        // Zero pnl gives a zero return for every trade, so all returns are equal.
        let trades = vec![trade(0.0, 0, 0), trade(0.0, 0, 0), trade(0.0, 0, 0)];
        let rep = report(trades, Vec::new());
        let hist = pnl_histogram(&rep, 10_000.0, 4);
        assert_eq!(hist.len(), 1);
        assert_eq!(hist[0].2, 3);
    }

    #[test]
    fn histogram_zero_bins_is_empty() {
        let rep = report(vec![trade(10.0, 0, 0)], Vec::new());
        assert!(pnl_histogram(&rep, 10_000.0, 0).is_empty());
    }
}
