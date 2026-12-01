// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Net gamma exposure as a function of price, and the level where it flips.

use crate::exposure::{by_strike_at, net_gex_sum};
use crate::types::Chain;

/// First multiplier of the profile, in thousandths (0.700).
pub const PROFILE_FIRST_PERMILLE: u32 = 700;
/// Last multiplier of the profile, in thousandths (1.300).
pub const PROFILE_LAST_PERMILLE: u32 = 1_300;
/// Step of the profile, in thousandths (0.005).
pub const PROFILE_STEP_PERMILLE: u32 = 5;
const PERMILLE: f64 = 1_000.0;

/// Net GEX in USD per 1% move with every forward and the spot multiplied by
/// m, for m from 0.70 to 1.30 in steps of 0.005 (121 points). Iv and time
/// are held fixed. Each point is (spot * m in USD, net GEX). The point at
/// m = 1 equals `totals(..).net_gex_usd_per_1pct`.
pub fn gex_profile(chain: &Chain, now_ms: i64, max_days: Option<f64>) -> Vec<(f64, f64)> {
    (PROFILE_FIRST_PERMILLE..=PROFILE_LAST_PERMILLE)
        .step_by(PROFILE_STEP_PERMILLE as usize)
        .map(|k| {
            let m = f64::from(k) / PERMILLE;
            let net = net_gex_sum(&by_strike_at(chain, now_ms, max_days, m));
            (chain.spot * m, net)
        })
        .collect()
}

/// Linear crossing of zero between two points of opposite sign.
fn crossing(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.0 + (0.0 - a.1) * (b.0 - a.0) / (b.1 - a.1)
}

/// The price where the profile changes sign, by linear interpolation between
/// the neighbouring non-zero points; the crossing nearest to `spot` when there
/// are several. `None` when the profile never changes sign.
pub fn flip_level(profile: &[(f64, f64)], spot: f64) -> Option<f64> {
    let signed: Vec<(f64, f64)> = profile
        .iter()
        .copied()
        .filter(|(x, y)| x.is_finite() && y.is_finite() && *y != 0.0)
        .collect();
    signed
        .windows(2)
        .filter(|w| (w[0].1 > 0.0) != (w[1].1 > 0.0))
        .map(|w| crossing(w[0], w[1]))
        .min_by(|a, b| (a - spot).abs().total_cmp(&(b - spot).abs()))
}
