// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Delta exposure (DEX) and gamma exposure (GEX) of a chain.
//!
//! Definitions:
//! - Row delta in coins: delta * oi_coins. DEX in USD: that times spot.
//!   Calls are positive, puts negative. This is the delta of all open
//!   options counted as if held long; who holds which side is not known.
//! - Row gamma exposure in USD per 1% move:
//!   sign * gamma * forward * 0.01 * oi_coins * spot, sign = +1 for calls
//!   and -1 for puts. Reading: a 1% move shifts the forward by 0.01 * F,
//!   which changes the delta of each coin of open interest by
//!   gamma * 0.01 * F coins, worth that times spot in dollars. The sign is
//!   the usual CONVENTION (dealers long calls, short puts); it is an
//!   assumption, not a measurement.
//!
//! Greeks come from [`crate::black76`] on each row's forward, iv and time
//! left at `now_ms`.

use crate::black76::{delta, gamma, year_fraction};
use crate::types::{Chain, OptionRow};

/// A 1% move as a fraction.
pub const ONE_PERCENT: f64 = 0.01;
/// Largest DEX or GEX of one row accepted, in USD. The largest row notional
/// in the captures (open interest times index) was 4.9e8 USD on Deribit BTC.
/// A row above this is counted in `rows_skipped`, which also keeps every sum
/// finite.
pub const MAX_ROW_EXPOSURE_USD: f64 = 1e12;
const MS_PER_DAY: f64 = 86_400_000.0;

/// Exposure of all expiries at one strike.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StrikeRow {
    /// Strike in quote currency per coin.
    pub strike: f64,
    pub call_oi_coins: f64,
    pub put_oi_coins: f64,
    /// Call delta times open interest times spot, USD. Positive.
    pub call_dex_usd: f64,
    /// Put delta times open interest times spot, USD. Negative.
    pub put_dex_usd: f64,
    pub net_dex_usd: f64,
    /// USD per 1% move, positive by the dealer sign convention.
    pub call_gex_usd_per_1pct: f64,
    /// USD per 1% move, negative by the dealer sign convention.
    pub put_gex_usd_per_1pct: f64,
    pub net_gex_usd_per_1pct: f64,
}

/// Chain-wide sums over the rows that passed the expiry filter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Totals {
    pub net_gex_usd_per_1pct: f64,
    pub net_dex_usd: f64,
    pub call_oi_coins: f64,
    pub put_oi_coins: f64,
    /// Rows inside the expiry filter whose greeks could be computed.
    pub rows_used: usize,
    /// Rows inside the expiry filter whose greeks could not be computed
    /// (expired at `now_ms`, or a forward, strike or iv that is not above 0).
    pub rows_skipped: usize,
    /// Strike with the largest call gamma exposure; `None` without calls.
    pub top_call_gamma_strike: Option<f64>,
    /// Strike with the largest put gamma exposure; `None` without puts.
    pub top_put_gamma_strike: Option<f64>,
}

/// DEX and GEX of one row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowExposure {
    pub dex_usd: f64,
    pub gex_usd_per_1pct: f64,
}

/// Exposure of one row with forward and spot both scaled by `m` (1.0 for the
/// snapshot). `None` when the greeks are undefined, or the DEX or GEX is not
/// finite or above `MAX_ROW_EXPOSURE_USD` in size.
pub fn row_exposure(row: &OptionRow, spot: f64, now_ms: i64, m: f64) -> Option<RowExposure> {
    let t = year_fraction(now_ms, row.expiry_ms);
    let (fwd, spot) = (row.forward * m, spot * m);
    let d = delta(fwd, row.strike, row.iv, t, row.call)?;
    let g = gamma(fwd, row.strike, row.iv, t)?;
    let sign = if row.call { 1.0 } else { -1.0 };
    let e = RowExposure {
        dex_usd: d * row.oi_coins * spot,
        gex_usd_per_1pct: sign * g * fwd * ONE_PERCENT * row.oi_coins * spot,
    };
    let ok = |v: f64| v.is_finite() && v.abs() <= MAX_ROW_EXPOSURE_USD;
    (ok(e.dex_usd) && ok(e.gex_usd_per_1pct)).then_some(e)
}

/// True when the row expires within `max_days` of `now_ms` (`None` = all).
fn in_window(row: &OptionRow, now_ms: i64, max_days: Option<f64>) -> bool {
    max_days.is_none_or(|d| (row.expiry_ms as f64 - now_ms as f64) / MS_PER_DAY <= d)
}

/// Rows inside the expiry filter with their exposure, and the count of rows
/// inside it whose greeks were undefined.
fn exposures(
    chain: &Chain,
    now_ms: i64,
    max_days: Option<f64>,
    m: f64,
) -> (Vec<(&OptionRow, RowExposure)>, usize) {
    let mut used = Vec::new();
    let mut skipped = 0;
    for row in chain.rows.iter().filter(|r| in_window(r, now_ms, max_days)) {
        match row_exposure(row, chain.spot, now_ms, m) {
            Some(e) => used.push((row, e)),
            None => skipped += 1,
        }
    }
    (used, skipped)
}

fn add_row(acc: &StrikeRow, row: &OptionRow, e: RowExposure) -> StrikeRow {
    let mut out = acc.clone();
    if row.call {
        out.call_oi_coins += row.oi_coins;
        out.call_dex_usd += e.dex_usd;
        out.call_gex_usd_per_1pct += e.gex_usd_per_1pct;
    } else {
        out.put_oi_coins += row.oi_coins;
        out.put_dex_usd += e.dex_usd;
        out.put_gex_usd_per_1pct += e.gex_usd_per_1pct;
    }
    out.net_dex_usd = out.call_dex_usd + out.put_dex_usd;
    out.net_gex_usd_per_1pct = out.call_gex_usd_per_1pct + out.put_gex_usd_per_1pct;
    out
}

/// Exposure per strike, summed over the expiries within `max_days`
/// (`None` = all), sorted by strike.
pub fn by_strike(chain: &Chain, now_ms: i64, max_days: Option<f64>) -> Vec<StrikeRow> {
    by_strike_at(chain, now_ms, max_days, 1.0)
}

/// `by_strike` with every forward and the spot scaled by `m`.
pub(crate) fn by_strike_at(
    chain: &Chain,
    now_ms: i64,
    max_days: Option<f64>,
    m: f64,
) -> Vec<StrikeRow> {
    let (mut used, _) = exposures(chain, now_ms, max_days, m);
    used.sort_by(|a, b| a.0.strike.total_cmp(&b.0.strike));
    let mut out: Vec<StrikeRow> = Vec::new();
    for (row, e) in used {
        match out.last_mut() {
            Some(last) if last.strike == row.strike => *last = add_row(last, row, e),
            _ => {
                let start = StrikeRow {
                    strike: row.strike,
                    ..StrikeRow::default()
                };
                out.push(add_row(&start, row, e));
            }
        }
    }
    out
}

/// Sum of one column, starting from +0.0 so an empty sum is never -0.0
/// (`Iterator::sum` of no f64 values gives -0.0).
pub fn column_sum(rows: &[StrikeRow], pick: impl Fn(&StrikeRow) -> f64) -> f64 {
    rows.iter().fold(0.0, |acc, r| acc + pick(r))
}

/// Sum of the net GEX column, the one sum `totals` and the profile share.
pub(crate) fn net_gex_sum(rows: &[StrikeRow]) -> f64 {
    column_sum(rows, |r| r.net_gex_usd_per_1pct)
}

/// Strike of the largest value of `pick` above zero.
fn top_strike(rows: &[StrikeRow], pick: impl Fn(&StrikeRow) -> f64) -> Option<f64> {
    rows.iter()
        .filter(|r| pick(r) > 0.0)
        .max_by(|a, b| pick(a).total_cmp(&pick(b)))
        .map(|r| r.strike)
}

/// Chain-wide totals over the expiries within `max_days` (`None` = all).
pub fn totals(chain: &Chain, now_ms: i64, max_days: Option<f64>) -> Totals {
    let (used, skipped) = exposures(chain, now_ms, max_days, 1.0);
    let strikes = by_strike(chain, now_ms, max_days);
    let sum = |f: fn(&StrikeRow) -> f64| column_sum(&strikes, f);
    Totals {
        net_gex_usd_per_1pct: net_gex_sum(&strikes),
        net_dex_usd: sum(|r| r.net_dex_usd),
        call_oi_coins: sum(|r| r.call_oi_coins),
        put_oi_coins: sum(|r| r.put_oi_coins),
        rows_used: used.len(),
        rows_skipped: skipped,
        top_call_gamma_strike: top_strike(&strikes, |r| r.call_gex_usd_per_1pct),
        top_put_gamma_strike: top_strike(&strikes, |r| -r.put_gex_usd_per_1pct),
    }
}

pub use crate::profile::{flip_level, gex_profile};
