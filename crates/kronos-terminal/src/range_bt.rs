// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Runs the backtest on one range of the loaded candles.

use kronos_backtest::{
    Config, Report,
    robustness::{self, Split, Stress},
    run_with,
    stats::{self, Stats},
};
use kronos_core::{Evaluation, Preset};

use crate::range::{self, RangeSel};

/// Out-of-sample split and cost stress for the current backtest.
pub struct Robust {
    pub split: Split,
    pub stress: Vec<Stress>,
}

/// The 1x row of the cost stress, taken from a backtest that is already in hand.
fn base_stress(report: &Report, start_equity: f64) -> Stress {
    let final_equity = report
        .equity
        .last()
        .copied()
        .map_or(start_equity, |x| if x.is_finite() { x } else { 0.0 });
    Stress {
        mult: 1.0,
        metrics: report.metrics.clone(),
        final_equity,
    }
}

/// Stress rows in order 1x, 2x, 3x: the 1x row comes from `report`, the rest are re-run.
pub(crate) fn stress_rows(
    run: &Preset,
    ev: &Evaluation,
    bars: &[kronos_core::Bar],
    cfg: &Config,
    report: &Report,
) -> Vec<Stress> {
    let rest: Vec<f64> = robustness::DEFAULT_STRESS
        .iter()
        .copied()
        .filter(|m| *m != 1.0)
        .collect();
    let mut rows = vec![base_stress(report, cfg.start_equity)];
    rows.extend(robustness::cost_stress(run, ev, bars, cfg, &rest));
    rows
}

/// Everything the backtest produces for one range of candles.
pub(crate) struct Ranged {
    pub(crate) report: Report,
    pub(crate) stats: Stats,
    pub(crate) robust: Robust,
    /// Index in the full bars of the first backtested candle.
    pub(crate) from: usize,
    pub(crate) len: usize,
}

/// Backtests only the candles inside `sel`. The first candle of the range can never be
/// entered, because `run_with` enters on the candle after a signal and the sliced
/// evaluation drops the signal of the candle before the range. Trade counts can therefore
/// differ slightly from the same period of an All run. `ev` is the evaluation of ALL `bars`, so
/// indicators are warm when the range starts. Report indices are relative to the range.
/// `Err` carries the reason when no candle is inside the range.
pub(crate) fn backtest_range(
    run: &Preset,
    ev: &Evaluation,
    bars: &[kronos_core::Bar],
    sel: &RangeSel,
    cfg: &Config,
    bar_ms: i64,
) -> Result<Ranged, String> {
    let r = range::range_indices(bars, sel);
    if r.is_empty() && !bars.is_empty() {
        return Err(range::empty_reason(bars, sel));
    }
    let (sub, sev) = (&bars[r.clone()], range::slice_eval(ev, r.clone()));
    let report = run_with(run, &sev, sub, cfg);
    let stats = stats::compute(&report, sub, cfg.start_equity, bar_ms);
    let split = robustness::split(
        &report,
        sub.len(),
        robustness::DEFAULT_IN_SAMPLE,
        cfg.start_equity,
    );
    let stress = stress_rows(run, &sev, sub, cfg, &report);
    Ok(Ranged {
        report,
        stats,
        robust: Robust { split, stress },
        from: r.start,
        len: sub.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kronos_backtest::Metrics;

    fn hourly(n: usize) -> Vec<kronos_core::Bar> {
        (0..n)
            .map(|i| {
                let x = i as f64;
                let c = 100.0 + (x * 0.21).sin() * 6.0 + (x * 0.043).sin() * 9.0;
                // 2026-06-01 00:00 UTC plus i hours.
                let t = 1_780_272_000_000 + i as i64 * 3_600_000;
                kronos_core::Bar::ohlcv(t, c - 0.3, c + 1.2, c - 1.2, c, 10.0)
            })
            .collect()
    }

    fn evaluated(bars: &[kronos_core::Bar]) -> (Preset, Evaluation) {
        let p = Preset::example_band_reclaim("BTC");
        let ev = p.evaluate(&p.check().unwrap(), bars);
        (p, ev)
    }

    fn day(s: &str) -> i64 {
        range::parse_ymd(s).unwrap()
    }

    #[test]
    fn range_all_matches_a_plain_backtest() {
        let b = hourly(720);
        let (p, ev) = evaluated(&b);
        let cfg = Config::default();
        let x = backtest_range(&p, &ev, &b, &RangeSel::All, &cfg, 3_600_000).unwrap();
        let plain = run_with(&p, &ev, &b, &cfg);
        assert_eq!((x.from, x.len), (0, 720));
        assert_eq!(x.report.trades.len(), plain.trades.len());
        assert_eq!(x.report.equity.len(), 720);
        assert_eq!(x.report.metrics.net_pnl, plain.metrics.net_pnl);
        let eq = |a: &[f64], b: &[f64]| {
            a.len() == b.len() && a.iter().zip(b).all(|(p, q)| p.to_bits() == q.to_bits())
        };
        assert!(eq(&x.report.equity, &plain.equity));
        let st = stats::compute(&plain, &b, cfg.start_equity, 3_600_000);
        assert_eq!(format!("{:?}", x.stats), format!("{st:?}"));
        let sp = robustness::split(&plain, 720, robustness::DEFAULT_IN_SAMPLE, cfg.start_equity);
        assert_eq!(x.robust.split.cut_idx, sp.cut_idx);
    }

    #[test]
    fn range_backtest_is_relative_and_only_inside_the_range() {
        let b = hourly(720);
        let (p, ev) = evaluated(&b);
        let sel = RangeSel::custom(day("2026-06-12"), day("2026-06-25"));
        let x = backtest_range(&p, &ev, &b, &sel, &Config::default(), 3_600_000).unwrap();
        assert_eq!((x.from, x.len), (264, 336));
        assert_eq!(x.report.equity.len(), 336);
        assert!(!x.report.trades.is_empty());
        for t in &x.report.trades {
            assert!(t.entry_idx < 336 && t.exit_idx < 336);
            assert!(b[range::to_full(x.from, t.entry_idx)].t_ms >= day("2026-06-12"));
        }
        assert_eq!(x.robust.stress.len(), robustness::DEFAULT_STRESS.len());
        assert!(x.robust.split.cut_idx <= 336);
    }

    #[test]
    fn last_days_follows_the_newest_candle() {
        let cfg = Config::default();
        let sel = RangeSel::Last { days: 2 };
        let (b1, b2) = (hourly(600), hourly(601));
        let (p, e1) = evaluated(&b1);
        let (_, e2) = evaluated(&b2);
        let x1 = backtest_range(&p, &e1, &b1, &sel, &cfg, 3_600_000).unwrap();
        let x2 = backtest_range(&p, &e2, &b2, &sel, &cfg, 3_600_000).unwrap();
        assert_eq!(x2.from, x1.from + 1);
        assert_eq!(x1.from + x1.len, 600);
        assert_eq!(x2.from + x2.len, 601);
    }

    #[test]
    fn empty_range_gives_a_reason_not_a_report() {
        let b = hourly(720);
        let (p, ev) = evaluated(&b);
        let sel = RangeSel::custom(day("2027-01-01"), day("2027-01-05"));
        let err = backtest_range(&p, &ev, &b, &sel, &Config::default(), 3_600_000)
            .err()
            .expect("empty range");
        assert_eq!(
            err,
            "No candles between 2027-01-01 and 2027-01-05. Loaded data covers 2026-06-01 to 2026-06-30."
        );
    }

    #[test]
    fn no_loaded_candles_still_runs_like_before() {
        let (p, ev) = evaluated(&[]);
        let x = backtest_range(&p, &ev, &[], &RangeSel::All, &Config::default(), 3_600_000);
        assert!(x.is_ok());
    }

    #[test]
    fn base_stress_uses_report_values() {
        let metrics = Metrics {
            trades: 4,
            net_pnl: 12.5,
            ..Metrics::default()
        };
        let mut r = Report {
            trades: vec![],
            equity: vec![1000.0, 1012.5],
            metrics,
        };
        let s = base_stress(&r, 1000.0);
        assert_eq!((s.mult, s.final_equity, s.metrics.trades), (1.0, 1012.5, 4));
        r.equity.clear();
        assert_eq!(base_stress(&r, 777.0).final_equity, 777.0);
        r.equity = vec![f64::NAN];
        assert_eq!(base_stress(&r, 777.0).final_equity, 0.0);
    }
}
