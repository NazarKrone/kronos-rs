// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Monte Carlo simulation over a backtest's trade returns.
//!
//! One backtest is one path through the market. Monte Carlo asks what the same
//! edge looks like over thousands of other paths:
//! - [`Method::Shuffle`] keeps every trade and randomises their order. The final
//!   return stays the same (returns compound), so it shows how deep the
//!   drawdowns and losing streaks could have been with the same trades.
//! - [`Method::Bootstrap`] draws trades with replacement. Some trades repeat and
//!   some drop out, so the final return varies too.
//! - [`Method::Blocks`] draws runs of consecutive trades with replacement (a
//!   circular block bootstrap). Shuffle and Bootstrap treat trades as independent,
//!   but real losses often come in clusters; blocks keep clusters up to the block
//!   length together, so drawdowns are not understated. A run that reaches the
//!   end of the trade list wraps to its start, which joins the last trade to the
//!   first: one transition per wrap that never happened. A block as long as the
//!   whole list makes every path a rotation of the same trades.
//!
//! Each trade return is a fraction of the equity just before that trade, and
//! paths compound: `equity *= 1 + r`. A path that reaches zero equity stays at
//! zero. Missed trades (`skip_frac`) count as a zero return.
//!
//! The generator is a seeded SplitMix64, so a given seed always gives the same
//! result, on every machine.

use crate::Report;

/// Paths kept in memory for the percentile fan chart. Summary numbers use every path.
const BAND_PATHS: usize = 500;
/// Upper bound on trades per simulated path.
pub const MAX_HORIZON: usize = 5_000;
/// Upper bound on the number of simulated paths.
pub const MAX_SIMS: usize = 100_000;
const HIST_BINS: usize = 30;
/// A final return below this counts as a loss. Absorbs float noise from the
/// multiplication order, so a break-even Shuffle is not a coin flip.
const LOSS_EPS: f64 = 1e-9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Shuffle,
    Bootstrap,
    Blocks,
}

/// Longest block the automatic rule picks.
const MAX_AUTO_BLOCK: usize = 20;

/// Block length used when none is set: about the square root of the trade
/// count, between 2 and 20, and never more than the trades there are.
pub fn auto_block_len(trades: usize) -> usize {
    let root = (trades as f64).sqrt().round() as usize;
    root.clamp(2, MAX_AUTO_BLOCK).min(trades.max(1))
}

#[derive(Clone, Debug, PartialEq)]
pub struct McConfig {
    pub method: Method,
    /// Number of simulated paths. Clamped to `1..=MAX_SIMS`.
    pub sims: usize,
    /// Trades per path. `None` = as many as the backtest had. Shuffle never goes above that.
    pub horizon: Option<usize>,
    /// A path counts as ruined once its drawdown reaches this fraction (0.5 = down 50% from a peak).
    pub ruin_dd: f64,
    /// Fraction of trades randomly missed (0.0 to 0.9), e.g. a missed alert or a fill that never came.
    pub skip_frac: f64,
    /// Consecutive trades per block for [`Method::Blocks`]. `None` or 0 = [`auto_block_len`].
    pub block_len: Option<usize>,
    pub seed: u64,
}

impl Default for McConfig {
    fn default() -> Self {
        Self {
            method: Method::Bootstrap,
            sims: 10_000,
            horizon: None,
            ruin_dd: 0.5,
            skip_frac: 0.0,
            block_len: None,
            seed: 0x5EED_0FC0_FFEE,
        }
    }
}

/// 5th, 25th, 50th, 75th and 95th percentile.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pctl {
    pub p5: f64,
    pub p25: f64,
    pub p50: f64,
    pub p75: f64,
    pub p95: f64,
}

impl Pctl {
    fn of(sorted: &[f64]) -> Self {
        Self {
            p5: quantile(sorted, 0.05),
            p25: quantile(sorted, 0.25),
            p50: quantile(sorted, 0.50),
            p75: quantile(sorted, 0.75),
            p95: quantile(sorted, 0.95),
        }
    }

    pub fn as_array(&self) -> [f64; 5] {
        [self.p5, self.p25, self.p50, self.p75, self.p95]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct McResult {
    pub method: Method,
    pub sims: usize,
    pub trades_per_path: usize,
    /// Final return per path as a fraction of start equity (0.12 = +12%).
    pub final_return: Pctl,
    /// Max drawdown per path, trade by trade, as a positive fraction.
    pub max_drawdown: Pctl,
    /// Longest run of losing trades per path.
    pub loss_streak: Pctl,
    /// Share of paths (0 to 1) that end below start equity.
    pub prob_loss: f64,
    /// Share of paths (0 to 1) whose drawdown reached `ruin_dd`.
    pub prob_ruin: f64,
    pub ruin_dd: f64,
    /// The backtest itself, in its real trade order: final return (fraction).
    pub actual_return: f64,
    /// The backtest itself: max drawdown trade by trade (positive fraction).
    pub actual_max_dd: f64,
    /// Share of paths (0 to 1) with a drawdown at or below the backtest's own.
    /// Near 0 means the real order was unusually kind. `NAN` when the paths are not
    /// comparable to the backtest (different trade count, or missed trades).
    pub actual_dd_rank: f64,
    /// Equity as a multiple of start, per trade step (index 0 = before any trade = 1.0),
    /// as `[p5, p25, p50, p75, p95]` over the kept paths.
    pub bands: Vec<[f64; 5]>,
    /// The real trade order as an equity multiple per step, same length as `bands`
    /// when the horizon equals the trade count, else shorter or longer.
    pub actual_path: Vec<f64>,
    /// Histogram of final returns: `(lo, hi, count)` with fractions.
    pub final_hist: Vec<(f64, f64, usize)>,
    /// Histogram of each path's max drawdown: `(lo, hi, count)` with positive fractions.
    pub dd_hist: Vec<(f64, f64, usize)>,
    /// The deepest max drawdown of any simulated path (positive fraction).
    pub worst_drawdown: f64,
    /// Consecutive trades per block that Blocks really used (never more than the
    /// trades there are or the trades per path); 0 for the other methods.
    pub block_len: usize,
}

impl McResult {
    /// True when every path ends at the same return, as Shuffle does when it uses
    /// every trade and none is missed: the order changes, the product does not.
    /// Then only the ride differs, so drawdowns are what is worth showing.
    pub fn finals_identical(&self) -> bool {
        (self.final_return.p95 - self.final_return.p5).abs() < LOSS_EPS
    }
}

/// Per-trade return: P&L divided by equity just before that trade (same rule as `stats`).
pub fn trade_returns(report: &Report, start_equity: f64) -> Vec<f64> {
    let mut before = start_equity;
    report
        .trades
        .iter()
        .map(|t| {
            let r = t.pnl / before;
            before += t.pnl;
            if r.is_finite() { r.max(-1.0) } else { 0.0 }
        })
        .collect()
}

/// Runs the simulation. Returns `None` with fewer than 2 trades, since there is
/// nothing to reorder or resample.
pub fn simulate(returns: &[f64], cfg: &McConfig) -> Option<McResult> {
    let clean: Vec<f64> = returns
        .iter()
        .map(|r| if r.is_finite() { r.max(-1.0) } else { 0.0 })
        .collect();
    if clean.len() < 2 {
        return None;
    }
    let sims = cfg.sims.clamp(1, MAX_SIMS);
    let horizon = horizon_for(cfg, clean.len());
    let skip = if cfg.skip_frac.is_finite() {
        cfg.skip_frac.clamp(0.0, 0.9)
    } else {
        0.0
    };
    let ruin_dd = if cfg.ruin_dd.is_finite() {
        cfg.ruin_dd.clamp(0.01, 1.0)
    } else {
        0.5
    };
    let block = block_for(cfg, clean.len());
    let job = Job {
        src: &clean,
        method: cfg.method,
        horizon,
        skip,
        block,
        keep: sims.min(BAND_PATHS).div_ceil(CHUNKS),
    };
    // A fixed chunk count keeps results identical on any number of cores.
    let parts: Vec<Part> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..CHUNKS)
            .map(|c| {
                let n = sims / CHUNKS + usize::from(c < sims % CHUNKS);
                let seed =
                    SplitMix64(cfg.seed ^ (c as u64).wrapping_mul(0xA24B_AED4_963E_E407)).next();
                let job = &job;
                scope.spawn(move || job.run(n, seed))
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("monte carlo worker"))
            .collect()
    });
    let mut finals = Vec::with_capacity(sims);
    let mut dds = Vec::with_capacity(sims);
    let mut streaks = Vec::with_capacity(sims);
    let mut kept: Vec<Vec<f64>> = Vec::new();
    for part in parts {
        finals.extend(part.finals);
        dds.extend(part.dds);
        streaks.extend(part.streaks);
        kept.extend(part.kept);
    }

    let actual = walk(&clean, true);
    let prob_loss = share(&finals, |f| f < -LOSS_EPS);
    let prob_ruin = share(&dds, |d| d >= ruin_dd - 1e-12);
    let actual_dd_rank = if horizon == clean.len() && skip == 0.0 {
        share(&dds, |d| d <= actual.max_dd + 1e-12)
    } else {
        f64::NAN
    };
    let final_hist = histogram(&finals, HIST_BINS);
    let dd_hist = histogram(&dds, HIST_BINS);
    let worst_drawdown = dds.iter().copied().fold(0.0_f64, f64::max);
    finals.sort_by(f64::total_cmp);
    dds.sort_by(f64::total_cmp);
    streaks.sort_by(f64::total_cmp);

    Some(McResult {
        method: cfg.method,
        sims,
        trades_per_path: horizon,
        final_return: Pctl::of(&finals),
        max_drawdown: Pctl::of(&dds),
        loss_streak: Pctl::of(&streaks),
        prob_loss,
        prob_ruin,
        ruin_dd,
        actual_return: actual.final_mult - 1.0,
        actual_max_dd: actual.max_dd,
        actual_dd_rank,
        bands: bands(&kept, horizon),
        actual_path: actual.curve,
        final_hist,
        dd_hist,
        worst_drawdown,
        block_len: if cfg.method == Method::Blocks {
            block.min(horizon)
        } else {
            0
        },
    })
}

/// Paths are split into this many independently seeded chunks, one thread each.
const CHUNKS: usize = 8;

struct Job<'a> {
    src: &'a [f64],
    method: Method,
    horizon: usize,
    skip: f64,
    /// Consecutive trades per block (Blocks only).
    block: usize,
    /// Curves this chunk keeps for the fan chart.
    keep: usize,
}

#[derive(Default)]
struct Part {
    finals: Vec<f64>,
    dds: Vec<f64>,
    streaks: Vec<f64>,
    kept: Vec<Vec<f64>>,
}

impl Job<'_> {
    fn run(&self, n: usize, seed: u64) -> Part {
        let mut rng = SplitMix64(seed);
        let mut order = self.src.to_vec();
        let mut path = Vec::with_capacity(self.horizon);
        let mut out = Part {
            finals: Vec::with_capacity(n),
            dds: Vec::with_capacity(n),
            streaks: Vec::with_capacity(n),
            kept: Vec::with_capacity(self.keep.min(n)),
        };
        for s in 0..n {
            self.draw(&mut order, &mut path, &mut rng);
            let w = walk(&path, s < self.keep);
            out.finals.push(w.final_mult - 1.0);
            out.dds.push(w.max_dd);
            out.streaks.push(w.loss_streak as f64);
            if s < self.keep {
                out.kept.push(w.curve);
            }
        }
        out
    }
}

fn horizon_for(cfg: &McConfig, n: usize) -> usize {
    let want = cfg.horizon.unwrap_or(n).clamp(1, MAX_HORIZON);
    match cfg.method {
        Method::Shuffle => want.min(n),
        Method::Bootstrap | Method::Blocks => want,
    }
}

fn block_for(cfg: &McConfig, n: usize) -> usize {
    cfg.block_len
        .filter(|b| *b > 0)
        .unwrap_or_else(|| auto_block_len(n))
        .clamp(1, n)
}

impl Job<'_> {
    /// Fills `path` with one simulated trade sequence. `order` is scratch space for the shuffle.
    fn draw(&self, order: &mut [f64], path: &mut Vec<f64>, rng: &mut SplitMix64) {
        let (src, horizon) = (self.src, self.horizon);
        path.clear();
        match self.method {
            Method::Shuffle => {
                order.copy_from_slice(src);
                // Partial Fisher-Yates: the first `horizon` slots end up a uniform random sample in random order.
                for i in 0..horizon {
                    let j = i + rng.below(order.len() - i);
                    order.swap(i, j);
                }
                path.extend_from_slice(&order[..horizon]);
            }
            Method::Bootstrap => {
                path.extend((0..horizon).map(|_| src[rng.below(src.len())]));
            }
            Method::Blocks => {
                // Circular blocks: a run that reaches the end of the list wraps to its start.
                while path.len() < horizon {
                    let mut at = rng.below(src.len());
                    let mut left = self.block.max(1).min(horizon - path.len());
                    // Copy whole slices instead of one modulo per trade.
                    while left > 0 {
                        let run = left.min(src.len() - at);
                        path.extend_from_slice(&src[at..at + run]);
                        left -= run;
                        at = 0;
                    }
                }
            }
        }
        if self.skip > 0.0 {
            for r in path.iter_mut() {
                if rng.unit() < self.skip {
                    *r = 0.0;
                }
            }
        }
    }
}

struct Walk {
    final_mult: f64,
    max_dd: f64,
    loss_streak: usize,
    curve: Vec<f64>,
}

/// Compounds a sequence of returns from 1.0, tracking drawdown and the longest losing run.
fn walk(returns: &[f64], keep_curve: bool) -> Walk {
    let mut eq = 1.0_f64;
    let mut peak = 1.0_f64;
    let mut max_dd = 0.0_f64;
    let (mut run, mut longest) = (0usize, 0usize);
    let mut curve = Vec::with_capacity(if keep_curve { returns.len() + 1 } else { 0 });
    if keep_curve {
        curve.push(eq);
    }
    for &r in returns {
        eq = (eq * (1.0 + r)).max(0.0);
        peak = peak.max(eq);
        max_dd = max_dd.max(1.0 - eq / peak);
        // An exact 0.0 is a missed trade: it neither extends nor resets the streak.
        if r < 0.0 {
            run += 1;
            longest = longest.max(run);
        } else if r != 0.0 {
            run = 0;
        }
        if keep_curve {
            curve.push(eq);
        }
    }
    Walk {
        final_mult: eq,
        max_dd,
        loss_streak: longest,
        curve,
    }
}

/// Per-step percentiles over the kept paths.
fn bands(paths: &[Vec<f64>], horizon: usize) -> Vec<[f64; 5]> {
    let mut col = Vec::with_capacity(paths.len());
    (0..=horizon)
        .map(|step| {
            col.clear();
            col.extend(paths.iter().filter_map(|p| p.get(step).copied()));
            col.sort_by(f64::total_cmp);
            Pctl::of(&col).as_array()
        })
        .collect()
}

fn share(v: &[f64], pred: impl Fn(f64) -> bool) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.iter().filter(|&&x| pred(x)).count() as f64 / v.len() as f64
}

/// Linear-interpolated quantile of a sorted slice. Empty gives 0.0.
fn quantile(sorted: &[f64], q: f64) -> f64 {
    match sorted.len() {
        0 => 0.0,
        1 => sorted[0],
        n => {
            let pos = q.clamp(0.0, 1.0) * (n - 1) as f64;
            let (lo, hi) = (pos.floor() as usize, pos.ceil() as usize);
            sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - lo as f64)
        }
    }
}

fn histogram(v: &[f64], bins: usize) -> Vec<(f64, f64, usize)> {
    if v.is_empty() || bins == 0 {
        return Vec::new();
    }
    let (lo, hi) = v
        .iter()
        .fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
    if hi - lo < 1e-12 {
        return vec![(lo, hi, v.len())];
    }
    let w = (hi - lo) / bins as f64;
    let mut counts = vec![0usize; bins];
    for &x in v {
        let k = (((x - lo) / w) as usize).min(bins - 1);
        counts[k] += 1;
    }
    counts
        .into_iter()
        .enumerate()
        .map(|(k, c)| {
            let a = lo + w * k as f64;
            let b = if k + 1 == bins { hi } else { a + w };
            (a, b, c)
        })
        .collect()
}

/// SplitMix64: small, fast, seedable, good enough for resampling.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform integer in `0..n` (n > 0) by multiply-shift (Lemire), no slow modulo.
    fn below(&mut self, n: usize) -> usize {
        ((u128::from(self.next()) * n as u128) >> 64) as usize
    }

    /// Uniform float in `[0, 1)`.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(method: Method, sims: usize) -> McConfig {
        McConfig {
            method,
            sims,
            ..McConfig::default()
        }
    }

    const MIXED: [f64; 8] = [0.02, -0.01, 0.03, -0.015, 0.01, -0.01, 0.025, -0.02];

    #[test]
    fn missed_trade_does_not_reset_loss_streak() {
        let w = walk(&[-0.1, 0.0, -0.1], false);
        assert_eq!(w.loss_streak, 2);
        let w = walk(&[-0.1, 0.05, -0.1], false);
        assert_eq!(w.loss_streak, 1);
    }

    #[test]
    fn break_even_shuffle_has_no_loss_chance() {
        let r = simulate(&[0.25, -0.2], &cfg(Method::Shuffle, 2_000)).unwrap();
        assert_eq!(r.prob_loss, 0.0);
        for v in r.final_return.as_array() {
            assert!(v.abs() < 1e-9, "{v}");
        }
    }

    #[test]
    fn dd_rank_only_when_paths_match_the_backtest() {
        let r = simulate(&MIXED, &cfg(Method::Shuffle, 200)).unwrap();
        assert!(r.actual_dd_rank.is_finite());
        let mut c = cfg(Method::Bootstrap, 200);
        assert!(simulate(&MIXED, &c).unwrap().actual_dd_rank.is_finite());
        c.horizon = Some(20);
        assert!(simulate(&MIXED, &c).unwrap().actual_dd_rank.is_nan());
        c.horizon = None;
        c.skip_frac = 0.2;
        assert!(simulate(&MIXED, &c).unwrap().actual_dd_rank.is_nan());
    }

    #[test]
    fn too_few_trades_gives_none() {
        assert!(simulate(&[], &McConfig::default()).is_none());
        assert!(simulate(&[0.01], &McConfig::default()).is_none());
    }

    #[test]
    fn same_seed_same_result() {
        let a = simulate(&MIXED, &cfg(Method::Bootstrap, 2_000)).unwrap();
        let b = simulate(&MIXED, &cfg(Method::Bootstrap, 2_000)).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn shuffle_keeps_final_return() {
        let r = simulate(&MIXED, &cfg(Method::Shuffle, 1_000)).unwrap();
        let fr = r.final_return;
        for v in fr.as_array() {
            assert!(
                (v - r.actual_return).abs() < 1e-12,
                "{v} vs {}",
                r.actual_return
            );
        }
        // The order changes, so drawdowns spread out.
        assert!(r.max_drawdown.p95 > r.max_drawdown.p5);
    }

    #[test]
    fn bootstrap_spreads_final_return() {
        let r = simulate(&MIXED, &cfg(Method::Bootstrap, 5_000)).unwrap();
        assert!(r.final_return.p95 > r.final_return.p5);
        let a = r.final_return.as_array();
        assert!(a.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn actual_path_matches_compounding() {
        let r = simulate(&[0.1, -0.5], &cfg(Method::Shuffle, 10)).unwrap();
        assert_eq!(r.actual_path.len(), 3);
        assert!((r.actual_path[1] - 1.1).abs() < 1e-12);
        assert!((r.actual_path[2] - 0.55).abs() < 1e-12);
        assert!((r.actual_return + 0.45).abs() < 1e-12);
        // Peak 1.1, trough 0.55: drawdown 50%.
        assert!((r.actual_max_dd - 0.5).abs() < 1e-12);
    }

    #[test]
    fn all_winners_never_lose_or_ruin() {
        let r = simulate(&[0.01, 0.02, 0.015], &cfg(Method::Bootstrap, 1_000)).unwrap();
        assert_eq!(r.prob_loss, 0.0);
        assert_eq!(r.prob_ruin, 0.0);
        assert_eq!(r.max_drawdown.p95, 0.0);
        assert_eq!(r.loss_streak.p95, 0.0);
    }

    #[test]
    fn all_losers_always_lose() {
        let r = simulate(&[-0.3, -0.35, -0.4], &cfg(Method::Bootstrap, 1_000)).unwrap();
        assert_eq!(r.prob_loss, 1.0);
        // Best case 0.7^3 = 0.343 of start, a 65.7% drawdown, past the 50% line.
        assert_eq!(r.prob_ruin, 1.0);
        assert_eq!(r.loss_streak.p5, 3.0);
    }

    #[test]
    fn total_loss_stays_at_zero() {
        let r = simulate(&[-1.5, 0.5], &cfg(Method::Shuffle, 50)).unwrap();
        assert_eq!(r.actual_path, vec![1.0, 0.0, 0.0]);
        assert_eq!(r.actual_max_dd, 1.0);
        assert_eq!(r.prob_ruin, 1.0);
    }

    #[test]
    fn horizon_rules() {
        let mut c = cfg(Method::Bootstrap, 100);
        c.horizon = Some(20);
        let r = simulate(&MIXED, &c).unwrap();
        assert_eq!(r.trades_per_path, 20);
        assert_eq!(r.bands.len(), 21);
        c.method = Method::Shuffle;
        let r = simulate(&MIXED, &c).unwrap();
        assert_eq!(
            r.trades_per_path,
            MIXED.len(),
            "shuffle cannot invent trades"
        );
    }

    #[test]
    fn bands_start_at_one_and_are_ordered() {
        let r = simulate(&MIXED, &cfg(Method::Bootstrap, 3_000)).unwrap();
        assert_eq!(r.bands[0], [1.0; 5]);
        assert!(r.bands.iter().all(|b| b.windows(2).all(|w| w[0] <= w[1])));
    }

    #[test]
    fn skipping_every_trade_flattens_paths() {
        let mut c = cfg(Method::Bootstrap, 500);
        c.skip_frac = 0.9;
        let r = simulate(&MIXED, &c).unwrap();
        let none = simulate(&MIXED, &cfg(Method::Bootstrap, 500)).unwrap();
        let spread = |p: Pctl| p.p95 - p.p5;
        assert!(spread(r.final_return) < spread(none.final_return));
    }

    #[test]
    fn drawdown_histogram_counts_every_path() {
        let r = simulate(&MIXED, &cfg(Method::Shuffle, 2_345)).unwrap();
        assert_eq!(r.dd_hist.iter().map(|b| b.2).sum::<usize>(), 2_345);
        let (lo, hi) = (r.dd_hist[0].0, r.dd_hist[r.dd_hist.len() - 1].1);
        assert!(lo >= 0.0 && hi <= 1.0, "drawdowns are fractions: {lo} {hi}");
    }

    #[test]
    fn worst_drawdown_bounds_the_percentiles() {
        let r = simulate(&MIXED, &cfg(Method::Shuffle, 2_000)).unwrap();
        assert!(r.worst_drawdown >= r.max_drawdown.p95);
        assert!(r.worst_drawdown <= 1.0);
        let calm = simulate(&[0.01, 0.02, 0.015], &cfg(Method::Bootstrap, 500)).unwrap();
        assert_eq!(calm.worst_drawdown, 0.0);
    }

    #[test]
    fn shuffle_of_all_trades_ends_every_path_at_the_same_return() {
        let shuffle = simulate(&MIXED, &cfg(Method::Shuffle, 1_000)).unwrap();
        assert!(shuffle.finals_identical());
        let boot = simulate(&MIXED, &cfg(Method::Bootstrap, 1_000)).unwrap();
        assert!(!boot.finals_identical());
        // Fewer trades per path: each path is a different sample, so finals vary.
        let mut part = cfg(Method::Shuffle, 1_000);
        part.horizon = Some(4);
        assert!(!simulate(&MIXED, &part).unwrap().finals_identical());
    }

    #[test]
    fn blocks_keep_runs_of_consecutive_trades() {
        // Distinct values, so each drawn value names its position in the source.
        let src: Vec<f64> = (1..=10).map(|i| i as f64 / 1000.0).collect();
        let job = Job {
            src: &src,
            method: Method::Blocks,
            horizon: 30,
            skip: 0.0,
            keep: 0,
            block: 4,
        };
        let mut rng = SplitMix64(11);
        let (mut order, mut path) = (src.clone(), Vec::new());
        job.draw(&mut order, &mut path, &mut rng);
        assert_eq!(path.len(), 30);
        let pos = |v: f64| src.iter().position(|x| *x == v).unwrap();
        for (k, w) in path.windows(2).enumerate() {
            // Steps inside a block follow the source order (wrapping at its end).
            if (k + 1) % 4 != 0 {
                assert_eq!(pos(w[1]), (pos(w[0]) + 1) % src.len(), "step {k}");
            }
        }
    }

    #[test]
    fn blocks_show_deeper_drawdowns_when_losses_cluster() {
        // 40 small wins, then 20 losses in a row. Independent draws break the
        // losing run apart; blocks keep it together.
        let clustered: Vec<f64> = (0..60)
            .map(|i| if i < 40 { 0.01 } else { -0.012 })
            .collect();
        let mut c = cfg(Method::Bootstrap, 4_000);
        let iid = simulate(&clustered, &c).unwrap();
        c.method = Method::Blocks;
        c.block_len = Some(10);
        let blocks = simulate(&clustered, &c).unwrap();
        assert!(
            blocks.max_drawdown.p50 > iid.max_drawdown.p50,
            "blocks {} vs independent {}",
            blocks.max_drawdown.p50,
            iid.max_drawdown.p50
        );
        assert!(
            blocks.final_return.p95 > blocks.final_return.p5,
            "finals vary"
        );
        assert_eq!(blocks.block_len, 10);
        assert_eq!(iid.block_len, 0, "only Blocks has a block length");
    }

    #[test]
    fn block_length_rules() {
        assert_eq!(auto_block_len(64), 8);
        assert_eq!(auto_block_len(2), 2);
        assert_eq!(auto_block_len(3), 2);
        assert_eq!(auto_block_len(10_000), 20);
        let mut c = cfg(Method::Blocks, 200);
        let auto = simulate(&MIXED, &c).unwrap().block_len;
        assert_eq!(auto, auto_block_len(MIXED.len()));
        c.block_len = Some(0);
        assert_eq!(
            simulate(&MIXED, &c).unwrap().block_len,
            auto,
            "0 means auto"
        );
        c.block_len = Some(500);
        assert_eq!(
            simulate(&MIXED, &c).unwrap().block_len,
            MIXED.len(),
            "never longer than the trade list"
        );
    }

    #[test]
    fn reported_block_length_is_the_one_really_used() {
        let mut c = cfg(Method::Blocks, 100);
        c.block_len = Some(6);
        c.horizon = Some(4);
        assert_eq!(
            simulate(&MIXED, &c).unwrap().block_len,
            4,
            "a 4-trade path cannot hold a 6-trade block"
        );
        c.horizon = Some(40);
        assert_eq!(simulate(&MIXED, &c).unwrap().block_len, 6);
    }

    #[test]
    fn a_block_wraps_from_the_last_trade_to_the_first() {
        let src = [0.001, 0.002, 0.003, 0.004, 0.005];
        let job = Job {
            src: &src,
            method: Method::Blocks,
            horizon: 5,
            skip: 0.0,
            keep: 0,
            block: 5,
        };
        let (mut order, mut path) = (src.to_vec(), Vec::new());
        for seed in 0..20 {
            job.draw(&mut order, &mut path, &mut SplitMix64(seed));
            let first = src.iter().position(|v| *v == path[0]).unwrap();
            let want: Vec<f64> = (0..5).map(|k| src[(first + k) % 5]).collect();
            assert_eq!(path, want, "seed {seed}: one full rotation of the list");
        }
    }

    #[test]
    fn blocks_are_seeded_and_follow_the_horizon() {
        let c = cfg(Method::Blocks, 1_000);
        assert_eq!(simulate(&MIXED, &c).unwrap(), simulate(&MIXED, &c).unwrap());
        let mut long = cfg(Method::Blocks, 300);
        long.horizon = Some(25);
        let r = simulate(&MIXED, &long).unwrap();
        assert_eq!(
            r.trades_per_path, 25,
            "blocks may run longer than the backtest"
        );
        assert_eq!(r.bands.len(), 26);
    }

    #[test]
    fn histogram_counts_every_path() {
        let r = simulate(&MIXED, &cfg(Method::Bootstrap, 4_321)).unwrap();
        assert_eq!(r.final_hist.iter().map(|b| b.2).sum::<usize>(), 4_321);
    }

    #[test]
    fn nan_and_clamps_are_safe() {
        let mut c = cfg(Method::Bootstrap, 0);
        c.ruin_dd = f64::NAN;
        c.skip_frac = f64::INFINITY;
        let r = simulate(&[f64::NAN, 0.01, -0.01], &c).unwrap();
        assert_eq!(r.sims, 1);
        assert_eq!(r.ruin_dd, 0.5);
        assert!(r.final_return.p50.is_finite());
    }

    #[test]
    fn quantile_interpolates() {
        let v = [0.0, 10.0];
        assert_eq!(quantile(&v, 0.5), 5.0);
        assert_eq!(quantile(&v, 0.05), 0.5);
        assert_eq!(quantile(&[], 0.5), 0.0);
    }

    #[test]
    fn rng_below_stays_in_range() {
        let mut g = SplitMix64(7);
        for n in [1usize, 2, 3, 17, 1000] {
            for _ in 0..2_000 {
                assert!(g.below(n) < n);
            }
        }
    }

    /// Release-build timing: `cargo test --release -p kronos-backtest mc_speed -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn mc_speed() {
        let rets: Vec<f64> = (0..500)
            .map(|i| if i % 3 == 0 { 0.02 } else { -0.008 })
            .collect();
        for sims in [10_000, 50_000] {
            let t0 = std::time::Instant::now();
            let r = simulate(&rets, &cfg(Method::Bootstrap, sims)).unwrap();
            println!(
                "{sims} paths x 500 trades: {:?} (median {:+.4})",
                t0.elapsed(),
                r.final_return.p50
            );
        }
    }
}
