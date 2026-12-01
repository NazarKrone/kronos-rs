// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Indicator math over whole series. Output index `i` only ever uses inputs
//! `0..=i`. Warmup slots are `NaN`.

use serde::{Deserialize, Serialize};

use crate::Bar;

fn nan_vec(n: usize) -> Vec<f64> {
    vec![f64::NAN; n]
}

/// Applies `f` to every full window of `len` values that contains no NaN.
fn rolling<F: Fn(&[f64]) -> f64>(xs: &[f64], len: usize, f: F) -> Vec<f64> {
    let mut out = nan_vec(xs.len());
    if len == 0 || len > xs.len() {
        return out;
    }
    for i in (len - 1)..xs.len() {
        let w = &xs[i + 1 - len..=i];
        if w.iter().all(|x| x.is_finite()) {
            out[i] = f(w);
        }
    }
    out
}

pub fn sma(xs: &[f64], len: usize) -> Vec<f64> {
    rolling(xs, len, |w| w.iter().sum::<f64>() / w.len() as f64)
}

pub fn rolling_sum(xs: &[f64], len: usize) -> Vec<f64> {
    rolling(xs, len, |w| w.iter().sum())
}

pub fn rolling_max(xs: &[f64], len: usize) -> Vec<f64> {
    rolling(xs, len, |w| w.iter().copied().fold(f64::MIN, f64::max))
}

pub fn rolling_min(xs: &[f64], len: usize) -> Vec<f64> {
    rolling(xs, len, |w| w.iter().copied().fold(f64::MAX, f64::min))
}

/// Population standard deviation over the window (what Bollinger uses).
pub fn stdev(xs: &[f64], len: usize) -> Vec<f64> {
    rolling(xs, len, |w| {
        let m = w.iter().sum::<f64>() / w.len() as f64;
        (w.iter().map(|x| (x - m).powi(2)).sum::<f64>() / w.len() as f64).sqrt()
    })
}

/// EMA seeded with the SMA of the first `len` finite values.
pub fn ema(xs: &[f64], len: usize) -> Vec<f64> {
    let mut out = nan_vec(xs.len());
    if len == 0 {
        return out;
    }
    let k = 2.0 / (len as f64 + 1.0);
    let mut seed = Vec::with_capacity(len.min(xs.len()));
    let mut prev = f64::NAN;
    for (i, &x) in xs.iter().enumerate() {
        if !x.is_finite() {
            continue;
        }
        if prev.is_nan() {
            seed.push(x);
            if seed.len() == len {
                prev = seed.iter().sum::<f64>() / len as f64;
                out[i] = prev;
            }
        } else {
            prev = x * k + prev * (1.0 - k);
            out[i] = prev;
        }
    }
    out
}

/// Wilder RSI. A window with no losses reads 100, no gains reads 0, flat reads 50.
/// Any NaN input restarts the warmup, so missing data never reads as "flat".
pub fn rsi(xs: &[f64], len: usize) -> Vec<f64> {
    let mut out = nan_vec(xs.len());
    if len == 0 {
        return out;
    }
    let n = len as f64;
    let to_rsi = |g: f64, l: f64| match (g > 0.0, l > 0.0) {
        (false, false) => 50.0,
        (_, false) => 100.0,
        _ => 100.0 - 100.0 / (1.0 + g / l),
    };
    let (mut seen, mut avg_g, mut avg_l) = (0usize, 0.0, 0.0);
    for i in 1..xs.len() {
        let d = xs[i] - xs[i - 1];
        if !d.is_finite() {
            (seen, avg_g, avg_l) = (0, 0.0, 0.0);
            continue;
        }
        let (g, l) = (d.max(0.0), (-d).max(0.0));
        seen += 1;
        if seen <= len {
            avg_g += g / n;
            avg_l += l / n;
            if seen < len {
                continue;
            }
        } else {
            avg_g = (avg_g * (n - 1.0) + g) / n;
            avg_l = (avg_l * (n - 1.0) + l) / n;
        }
        out[i] = to_rsi(avg_g, avg_l);
    }
    out
}

/// Bollinger bands: (mid, upper, lower).
pub fn bollinger(xs: &[f64], len: usize, k: f64) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let mid = sma(xs, len);
    let sd = stdev(xs, len);
    let upper = mid.iter().zip(&sd).map(|(m, s)| m + k * s).collect();
    let lower = mid.iter().zip(&sd).map(|(m, s)| m - k * s).collect();
    (mid, upper, lower)
}

/// Wilder ATR.
pub fn atr(bars: &[Bar], len: usize) -> Vec<f64> {
    let tr: Vec<f64> = bars
        .iter()
        .enumerate()
        .map(|(i, b)| match i {
            0 => b.high - b.low,
            _ => {
                let pc = bars[i - 1].close;
                (b.high - b.low)
                    .max((b.high - pc).abs())
                    .max((b.low - pc).abs())
            }
        })
        .collect();
    let mut out = nan_vec(bars.len());
    if len == 0 || bars.len() < len {
        return out;
    }
    let n = len as f64;
    let mut prev = tr[..len].iter().sum::<f64>() / n;
    out[len - 1] = prev;
    for i in len..bars.len() {
        prev = (prev * (n - 1.0) + tr[i]) / n;
        out[i] = prev;
    }
    out
}

/// Rolling VWAP over `len` bars on typical price.
pub fn vwap(bars: &[Bar], len: usize) -> Vec<f64> {
    let pv: Vec<f64> = bars
        .iter()
        .map(|b| (b.high + b.low + b.close) / 3.0 * b.volume)
        .collect();
    let v: Vec<f64> = bars.iter().map(|b| b.volume).collect();
    let spv = rolling_sum(&pv, len);
    let sv = rolling_sum(&v, len);
    spv.iter()
        .zip(&sv)
        .map(|(a, b)| if *b > 0.0 { a / b } else { f64::NAN })
        .collect()
}

/// What an anchored VWAP restarts on. All periods are UTC; weeks start on Monday.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    Day,
    Week,
    Month,
}

const MS_PER_DAY: i64 = 86_400_000;

/// Year and month number (months since year 0) of a day count since 1970-01-01.
fn month_index(days: i64) -> i64 {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    year * 12 + month - 1
}

/// Id of the UTC period that holds `t_ms`; it changes exactly when a new period begins.
fn period_id(t_ms: i64, anchor: Anchor) -> i64 {
    let days = t_ms.div_euclid(MS_PER_DAY);
    match anchor {
        Anchor::Day => days,
        // 1970-01-01 was a Thursday, so shifting by 3 puts Monday at a multiple of 7.
        Anchor::Week => (days + 3).div_euclid(7),
        Anchor::Month => month_index(days),
    }
}

/// VWAP on typical price since the start of the current UTC day, week or month.
///
/// Restarts on the first candle of each new period. The loaded candles usually begin
/// mid-period, and a sum over a partial period is not the true anchored value, so the
/// output is `NaN` until the first period boundary inside the data has been seen.
/// Also `NaN` while the summed volume is 0. One pass, no look-ahead.
pub fn anchored_vwap(bars: &[Bar], anchor: Anchor) -> Vec<f64> {
    let mut out = nan_vec(bars.len());
    let Some(first) = bars.first() else {
        return out;
    };
    let mut period = period_id(first.t_ms, anchor);
    let (mut spv, mut sv) = (0.0, 0.0);
    let mut complete = false;
    for (i, b) in bars.iter().enumerate() {
        let id = period_id(b.t_ms, anchor);
        if id != period {
            period = id;
            complete = true;
            (spv, sv) = (0.0, 0.0);
        }
        spv += (b.high + b.low + b.close) / 3.0 * b.volume;
        sv += b.volume;
        if complete && sv > 0.0 {
            out[i] = spv / sv;
        }
    }
    out
}

/// Rolling cumulative volume delta (buy minus sell). `NaN` when the feed has no side data.
pub fn cvd(bars: &[Bar], len: usize) -> Vec<f64> {
    let delta: Vec<f64> = bars
        .iter()
        .map(|b| match (b.buy_volume, b.sell_volume) {
            (Some(buy), Some(sell)) => buy - sell,
            _ => f64::NAN,
        })
        .collect();
    rolling_sum(&delta, len)
}

/// Rolling taker buy share: buy / (buy + sell) over the last `len` candles, in 0..=1.
/// `NaN` until `len` candles exist, when any candle in the window has no side data,
/// or when the window traded nothing.
pub fn buy_ratio(bars: &[Bar], len: usize) -> Vec<f64> {
    let side = |f: fn(&Bar) -> Option<f64>| -> Vec<f64> {
        bars.iter().map(|b| f(b).unwrap_or(f64::NAN)).collect()
    };
    let buy = side(|b| b.buy_volume);
    let total: Vec<f64> = buy
        .iter()
        .zip(side(|b| b.sell_volume))
        .map(|(b, s)| b + s)
        .collect();
    let sb = rolling_sum(&buy, len);
    let st = rolling_sum(&total, len);
    sb.iter()
        .zip(&st)
        .map(|(b, t)| {
            if *t > 0.0 {
                (b / t).clamp(0.0, 1.0)
            } else {
                f64::NAN
            }
        })
        .collect()
}

/// Number of price bins the series versions of the volume profile use.
pub const PROFILE_BINS: usize = 48;
/// Share of the volume the value area holds.
pub const VALUE_AREA: f64 = 0.70;

/// Volume by price: `bins` equal-width bins from `lo` to `hi`, each holding base-asset volume.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub lo: f64,
    pub hi: f64,
    pub bins: Vec<f64>,
}

impl Profile {
    fn width(&self) -> f64 {
        (self.hi - self.lo) / self.bins.len() as f64
    }
}

/// A candle that can be placed on a profile: finite prices, low <= high, volume >= 0.
fn usable(b: &Bar) -> bool {
    b.low.is_finite()
        && b.high.is_finite()
        && b.low <= b.high
        && b.volume.is_finite()
        && b.volume >= 0.0
}

/// Spreads every usable candle's volume over its own low..high range into `out`
/// (cleared and resized to `n` bins). Returns (lo, hi), or `None` when there is no
/// volume or no price range.
fn fill_profile(bars: &[Bar], n: usize, out: &mut Vec<f64>) -> Option<(f64, f64)> {
    out.clear();
    if n == 0 {
        return None;
    }
    let live = || bars.iter().filter(|b| usable(b));
    // One pass for the three window numbers (same order of operations as three passes).
    let (mut lo, mut hi, mut total) = (f64::INFINITY, f64::NEG_INFINITY, 0.0);
    for b in live() {
        lo = f64::min(lo, b.low);
        hi = f64::max(hi, b.high);
        total += b.volume;
    }
    if hi <= lo || total <= 0.0 {
        return None;
    }
    out.resize(n, 0.0);
    let w = (hi - lo) / n as f64;
    let bin_of = |px: f64| (((px - lo) / w) as usize).min(n - 1);
    for b in live().filter(|b| b.volume > 0.0) {
        let (first, last) = (bin_of(b.low), bin_of(b.high));
        if b.low == b.high {
            out[first] += b.volume;
            continue;
        }
        let per_price = b.volume / (b.high - b.low);
        for (k, slot) in out.iter_mut().enumerate().take(last + 1).skip(first) {
            let over = b.high.min(lo + (k + 1) as f64 * w) - b.low.max(lo + k as f64 * w);
            *slot += per_price * over.max(0.0);
        }
    }
    Some((lo, hi))
}

/// Volume profile of `bars` in `bins` equal price bins. `None` when there are no candles,
/// `bins` is 0, the total volume is 0, or the candles span no price range.
/// Candles with a non-finite price or volume are left out.
pub fn volume_profile(bars: &[Bar], bins: usize) -> Option<Profile> {
    let mut buf = Vec::new();
    let (lo, hi) = fill_profile(bars, bins, &mut buf)?;
    Some(Profile { lo, hi, bins: buf })
}

/// Middle price of the fullest bin; the lowest such bin on a tie. `NaN` for an empty profile.
pub fn poc(p: &Profile) -> f64 {
    match poc_index(p) {
        Some(k) => p.lo + (k as f64 + 0.5) * p.width(),
        None => f64::NAN,
    }
}

fn poc_index(p: &Profile) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (k, &v) in p.bins.iter().enumerate() {
        if best.is_none_or(|(_, bv)| v > bv) {
            best = Some((k, v));
        }
    }
    best.map(|(k, _)| k)
}

/// (low, high) price of the smallest block of neighbouring bins around the POC holding at
/// least `share` of the volume. Starts at the POC bin and keeps adding the neighbour with
/// more volume, the lower one on a tie. `(NaN, NaN)` for an empty profile.
pub fn value_area(p: &Profile, share: f64) -> (f64, f64) {
    let Some(k) = poc_index(p) else {
        return (f64::NAN, f64::NAN);
    };
    let target = share * p.bins.iter().sum::<f64>();
    let (mut a, mut b, mut held) = (k, k, p.bins[k]);
    while held < target && (a > 0 || b + 1 < p.bins.len()) {
        let below = if a > 0 {
            p.bins[a - 1]
        } else {
            f64::NEG_INFINITY
        };
        let above = p.bins.get(b + 1).copied().unwrap_or(f64::NEG_INFINITY);
        if below >= above {
            a -= 1;
            held += below;
        } else {
            b += 1;
            held += above;
        }
    }
    let w = p.width();
    (p.lo + a as f64 * w, p.lo + (b + 1) as f64 * w)
}

/// Point of control, value area high and value area low of the profile of each window
/// of `lookback` candles ending at i, from one profile per window.
/// One bin buffer is reused for every window.
pub fn vp_all(bars: &[Bar], lookback: usize) -> [Vec<f64>; 3] {
    let mut out = [
        nan_vec(bars.len()),
        nan_vec(bars.len()),
        nan_vec(bars.len()),
    ];
    if lookback == 0 || lookback > bars.len() {
        return out;
    }
    let mut buf = Vec::with_capacity(PROFILE_BINS);
    for i in (lookback - 1)..bars.len() {
        let window = &bars[i + 1 - lookback..=i];
        if let Some((lo, hi)) = fill_profile(window, PROFILE_BINS, &mut buf) {
            let p = Profile {
                lo,
                hi,
                bins: std::mem::take(&mut buf),
            };
            let (val, vah) = value_area(&p, VALUE_AREA);
            out[0][i] = poc(&p);
            out[1][i] = vah;
            out[2][i] = val;
            buf = p.bins;
        }
    }
    out
}

/// Point of control of the last `lookback` candles.
pub fn vp_poc(bars: &[Bar], lookback: usize) -> Vec<f64> {
    let [poc, _, _] = vp_all(bars, lookback);
    poc
}

/// Top of the value area of the last `lookback` candles.
pub fn vp_vah(bars: &[Bar], lookback: usize) -> Vec<f64> {
    let [_, vah, _] = vp_all(bars, lookback);
    vah
}

/// Bottom of the value area of the last `lookback` candles.
pub fn vp_val(bars: &[Bar], lookback: usize) -> Vec<f64> {
    let [_, _, val] = vp_all(bars, lookback);
    val
}

/// Rolling (short liqs - long liqs) / total liqs, in [-1, 1]. Positive means shorts
/// are being forced out. `NaN` without liquidation data or with zero total.
pub fn liq_imbalance(bars: &[Bar], len: usize) -> Vec<f64> {
    let get = |f: fn(&Bar) -> Option<f64>| -> Vec<f64> {
        bars.iter().map(|b| f(b).unwrap_or(f64::NAN)).collect()
    };
    let longs = rolling_sum(&get(|b| b.liq_long_usd), len);
    let shorts = rolling_sum(&get(|b| b.liq_short_usd), len);
    longs
        .iter()
        .zip(&shorts)
        .map(|(l, s)| {
            if l + s > 0.0 {
                (s - l) / (s + l)
            } else {
                f64::NAN
            }
        })
        .collect()
}

/// Realized volatility ratio: stdev of log returns over `fast` divided by over `slow`.
/// Above 1 means the market is moving more than usual.
pub fn vol_ratio(xs: &[f64], fast: usize, slow: usize) -> Vec<f64> {
    let mut rets = nan_vec(xs.len());
    for i in 1..xs.len() {
        if xs[i] > 0.0 && xs[i - 1] > 0.0 {
            rets[i] = (xs[i] / xs[i - 1]).ln();
        }
    }
    let f = stdev(&rets, fast);
    let s = stdev(&rets, slow);
    f.iter()
        .zip(&s)
        .map(|(a, b)| if *b > 0.0 { a / b } else { f64::NAN })
        .collect()
}

/// Fibonacci retracement price inside the swing range of the last `lookback` bars.
/// `level` 0.0 = swing high, 1.0 = swing low, 0.618 = the golden pocket.
pub fn swing_fib(bars: &[Bar], lookback: usize, level: f64) -> Vec<f64> {
    let highs: Vec<f64> = bars.iter().map(|b| b.high).collect();
    let lows: Vec<f64> = bars.iter().map(|b| b.low).collect();
    let hh = rolling_max(&highs, lookback);
    let ll = rolling_min(&lows, lookback);
    hh.iter()
        .zip(&ll)
        .map(|(h, l)| h - (h - l) * level)
        .collect()
}

#[cfg(test)]
#[path = "indicators_tests.rs"]
mod avwap_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn huge_length_gives_all_nan() {
        let xs: Vec<f64> = (0..50).map(f64::from).collect();
        let big = 1_000_000_000_000usize;
        for out in [
            super::sma(&xs, big),
            super::ema(&xs, big),
            super::rsi(&xs, big),
            super::rolling_max(&xs, big),
            super::vol_ratio(&xs, 5, big),
        ] {
            assert_eq!(out.len(), 50);
            assert!(out.iter().all(|v| v.is_nan()));
        }
        assert!(super::sma(&xs, usize::MAX).iter().all(|v| v.is_nan()));
    }

    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn sma_warmup_and_value() {
        let s = sma(&[1.0, 2.0, 3.0, 4.0], 2);
        assert!(s[0].is_nan());
        assert!(close(s[1], 1.5) && close(s[3], 3.5));
    }

    #[test]
    fn rsi_extremes() {
        let up: Vec<f64> = (1..=30).map(f64::from).collect();
        assert!(close(*rsi(&up, 14).last().unwrap(), 100.0));
        let flat = vec![5.0; 30];
        assert!(close(*rsi(&flat, 14).last().unwrap(), 50.0));
        let down: Vec<f64> = (1..=30).rev().map(f64::from).collect();
        assert!(close(*rsi(&down, 14).last().unwrap(), 0.0));
    }

    #[test]
    fn rsi_of_missing_data_is_nan() {
        let xs = vec![f64::NAN; 40];
        assert!(rsi(&xs, 14).iter().all(|v| v.is_nan()));
        let mut gap: Vec<f64> = (1..=40).map(f64::from).collect();
        gap[20] = f64::NAN;
        let r = rsi(&gap, 14);
        assert!(
            r[21].is_nan() && r[34].is_nan(),
            "warmup restarts after a gap"
        );
        assert!(r[35].is_finite());
    }

    #[test]
    fn ema_seeds_with_sma() {
        let e = ema(&[2.0, 4.0, 6.0, 8.0], 3);
        assert!(e[1].is_nan());
        assert!(close(e[2], 4.0));
        assert!(close(e[3], 8.0 * 0.5 + 4.0 * 0.5));
    }

    #[test]
    fn bollinger_flat_series_has_zero_width() {
        let (m, u, l) = bollinger(&[3.0; 25], 20, 2.0);
        assert!(close(m[24], 3.0) && close(u[24], 3.0) && close(l[24], 3.0));
    }

    #[test]
    fn swing_fib_levels() {
        let t0 = 1_764_000_000_000;
        let bars = vec![
            Bar::ohlcv(t0, 10.0, 12.0, 9.0, 11.0, 1.0),
            Bar::ohlcv(t0 + 60_000, 11.0, 20.0, 10.0, 19.0, 1.0),
        ];
        let half = swing_fib(&bars, 2, 0.5);
        assert!(close(half[1], 14.5));
    }
    fn flow_bar(i: i64, buy: Option<f64>, sell: Option<f64>) -> Bar {
        let mut b = Bar::ohlcv(1_764_000_000_000 + i * 60_000, 10.0, 11.0, 9.0, 10.0, 5.0);
        b.buy_volume = buy;
        b.sell_volume = sell;
        b
    }

    #[test]
    fn buy_ratio_values_and_warmup() {
        let bars = vec![
            flow_bar(0, Some(3.0), Some(1.0)),
            flow_bar(1, Some(1.0), Some(3.0)),
            flow_bar(2, Some(6.0), Some(2.0)),
        ];
        let r = buy_ratio(&bars, 2);
        assert!(r[0].is_nan());
        assert!(close(r[1], 0.5));
        assert!(close(r[2], 7.0 / 12.0));
        assert!(buy_ratio(&bars, 4).iter().all(|v| v.is_nan()));
        assert!(buy_ratio(&bars, 0).iter().all(|v| v.is_nan()));
    }

    #[test]
    fn buy_ratio_is_nan_without_side_data_or_volume() {
        let bars = vec![
            flow_bar(0, None, None),
            flow_bar(1, Some(2.0), Some(2.0)),
            flow_bar(2, Some(4.0), Some(0.0)),
            flow_bar(3, Some(0.0), Some(0.0)),
            flow_bar(4, Some(0.0), Some(0.0)),
        ];
        let r = buy_ratio(&bars, 2);
        assert!(r[1].is_nan(), "window holds a candle with no side data");
        assert!(close(r[2], 6.0 / 8.0));
        assert!(close(buy_ratio(&bars, 1)[2], 1.0));
        assert!(r[3].is_finite() && close(r[3], 1.0));
        assert!(r[4].is_nan(), "window total is 0");
        // Only one side recorded counts as no data.
        let half = vec![flow_bar(0, Some(1.0), None)];
        assert!(buy_ratio(&half, 1)[0].is_nan());
    }

    fn pbar(i: i64, low: f64, high: f64, vol: f64) -> Bar {
        Bar::ohlcv(1_764_000_000_000 + i * 60_000, low, high, low, high, vol)
    }

    #[test]
    fn profile_spreads_volume_by_overlap() {
        // Range 0..4 in 4 bins. One candle covers 0..2 (volume 4), one is a point at 3.5.
        let bars = vec![
            pbar(0, 0.0, 2.0, 4.0),
            pbar(1, 3.5, 3.5, 2.0),
            pbar(2, 4.0, 4.0, 0.0),
        ];
        let p = volume_profile(&bars, 4).unwrap();
        assert!(close(p.lo, 0.0) && close(p.hi, 4.0));
        let want = [2.0, 2.0, 0.0, 2.0];
        for (a, b) in p.bins.iter().zip(want) {
            assert!(close(*a, b), "{:?}", p.bins);
        }
        let total: f64 = p.bins.iter().sum();
        assert!(close(total, 6.0));
    }

    #[test]
    fn profile_edge_cases_give_none() {
        let flat = vec![pbar(0, 5.0, 5.0, 3.0), pbar(1, 5.0, 5.0, 3.0)];
        assert!(volume_profile(&[], 4).is_none());
        assert!(volume_profile(&flat, 4).is_none(), "no price range");
        assert!(volume_profile(&[pbar(0, 1.0, 2.0, 1.0)], 0).is_none());
        assert!(volume_profile(&[pbar(0, 1.0, 2.0, 0.0)], 4).is_none());
        let top = volume_profile(&[pbar(0, 1.0, 2.0, 1.0)], 3).unwrap();
        assert!(
            close(top.bins.iter().sum::<f64>(), 1.0),
            "high edge lands in the last bin"
        );
    }

    #[test]
    fn poc_is_middle_of_fullest_bin_lowest_on_tie() {
        let p = Profile {
            lo: 10.0,
            hi: 14.0,
            bins: vec![1.0, 5.0, 5.0, 2.0],
        };
        assert!(close(poc(&p), 11.5));
        assert!(
            poc(&Profile {
                lo: 0.0,
                hi: 1.0,
                bins: vec![]
            })
            .is_nan()
        );
    }

    #[test]
    fn value_area_grows_toward_the_heavier_side() {
        let p = Profile {
            lo: 0.0,
            hi: 5.0,
            bins: vec![1.0, 2.0, 10.0, 3.0, 4.0],
        };
        // Total 20, 70% is 14. POC bin 2 holds 10; its neighbours hold 2 and 3, so bin 3 joins (13).
        // Still short: neighbours now hold 2 (bin 1) and 4 (bin 4), so bin 4 joins (17).
        assert_eq!(value_area(&p, 0.7), (2.0, 5.0));
        // Tie goes to the lower bin.
        let t = Profile {
            lo: 0.0,
            hi: 3.0,
            bins: vec![3.0, 6.0, 3.0],
        };
        assert_eq!(value_area(&t, 0.7), (0.0, 2.0));
        // Whole profile when share is 1; just the POC bin when the share is tiny.
        assert_eq!(value_area(&p, 1.0), (0.0, 5.0));
        assert_eq!(value_area(&p, 0.1), (2.0, 3.0));
        let (a, b) = value_area(
            &Profile {
                lo: 0.0,
                hi: 1.0,
                bins: vec![],
            },
            0.7,
        );
        assert!(a.is_nan() && b.is_nan());
    }

    fn wavy(n: usize) -> Vec<Bar> {
        (0..n)
            .map(|i| {
                let c = 100.0 + (i as f64 * 0.31).sin() * 8.0 + (i % 5) as f64;
                pbar(i as i64, c - 1.5, c + 2.0, 1.0 + (i % 7) as f64)
            })
            .collect()
    }

    #[test]
    fn profile_series_warmup_order_and_no_lookahead() {
        let bars = wavy(120);
        let (poc_s, vah, val) = (vp_poc(&bars, 30), vp_vah(&bars, 30), vp_val(&bars, 30));
        assert!(poc_s[..29].iter().all(|v| v.is_nan()));
        for i in 29..bars.len() {
            assert!(val[i] <= poc_s[i] && poc_s[i] <= vah[i], "i={i}");
            let p = volume_profile(&bars[i - 29..=i], PROFILE_BINS).unwrap();
            assert_eq!(poc_s[i], poc(&p));
            assert_eq!((val[i], vah[i]), value_area(&p, VALUE_AREA));
        }
        let cuts = [
            vp_poc(&bars[..70], 30),
            vp_vah(&bars[..70], 30),
            vp_val(&bars[..70], 30),
        ];
        let fulls = [&poc_s, &vah, &val];
        for (cut, full) in cuts.iter().zip(fulls) {
            for i in 0..70 {
                assert!(
                    (cut[i].is_nan() && full[i].is_nan()) || cut[i] == full[i],
                    "i={i}"
                );
            }
        }
        assert!(vp_poc(&bars, 0).iter().all(|v| v.is_nan()));
        assert!(vp_vah(&bars, 500).iter().all(|v| v.is_nan()));
    }

    #[test]
    fn the_three_series_come_from_one_pass_and_match_the_single_ones() {
        let bars = wavy(80);
        let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        let [a, b, c] = vp_all(&bars, 25);
        assert_eq!(bits(&a), bits(&vp_poc(&bars, 25)));
        assert_eq!(bits(&b), bits(&vp_vah(&bars, 25)));
        assert_eq!(bits(&c), bits(&vp_val(&bars, 25)));
        assert!(a[24].is_finite() && b[24] >= a[24] && c[24] <= a[24]);
    }

    #[test]
    fn profile_series_is_nan_when_window_has_no_range() {
        let bars = vec![pbar(0, 5.0, 5.0, 1.0); 5];
        assert!(vp_poc(&bars, 3).iter().all(|v| v.is_nan()));
    }

    /// `cargo test --release -p kronos-core profile_speed -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn profile_speed() {
        let bars = wavy(5_000);
        for lookback in [200, 2_000] {
            let t0 = std::time::Instant::now();
            let out = vp_poc(&bars, lookback);
            let one = t0.elapsed();
            let t1 = std::time::Instant::now();
            // What the graph does when all three nodes are on the chart.
            let all = vp_all(&bars, lookback);
            std::hint::black_box((&out, &all));
            println!(
                "vp_poc 5000 candles, lookback {lookback}: {one:?}; all three in one pass: {:?}",
                t1.elapsed()
            );
        }
    }
}
